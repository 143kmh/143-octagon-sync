//! Explicitly selected run files only. No background tasks, telemetry, or game hooks.
use cap_std::{ambient_authority, fs::Dir};
use reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{env, error::Error, io::{self, Read, Write}, path::{Component, Path}, time::Duration};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const ENDPOINT: &str = "https://143aim.club/api/octagon/desktop";
const MAX_FILE: usize = 128 * 1024;
const MAX_BATCH: usize = 512 * 1024;
const MAX_FILES: usize = 10;

#[derive(Serialize)]
struct RunFile { filename: String, raw: String }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Submission<'a> { match_id: &'a str, files: &'a [RunFile] }
#[derive(Deserialize)]
struct Receipt { pending: u32, duplicates: u32 }

fn valid_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
        && name.chars().count() <= 180
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
        && name.to_ascii_lowercase().ends_with(".json")
}

fn valid_match(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_json(raw: &str) -> bool {
    if raw.contains('\0') { return false; }
    let clean = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    matches!(serde_json::from_str::<serde_json::Value>(clean),
        Ok(serde_json::Value::Object(_)) | Ok(serde_json::Value::Array(_)))
}

fn read_run(dir: &Dir, name: &str) -> Result<RunFile> {
    if !valid_name(name) { return Err("Select a direct JSON filename, not a path".into()); }
    let before = dir.symlink_metadata(name)?;
    if !before.is_file() || before.file_type().is_symlink() || before.len() > MAX_FILE as u64 {
        return Err("File must be a regular JSON file, at most 128 KiB; no symlinks".into());
    }
    // All filesystem operations below use the chosen directory capability.
    // Even a path substitution must stay inside that directory.
    let file = dir.open(name)?;
    if !file.metadata()?.is_file() { return Err("Not a regular file".into()); }
    let mut data = Vec::new();
    file.take((MAX_FILE + 1) as u64).read_to_end(&mut data)?;
    if data.len() > MAX_FILE { return Err("File too large".into()); }
    let raw = String::from_utf8(data)?;
    if !valid_json(&raw) { return Err("Expected a UTF-8 JSON object or array".into()); }
    Ok(RunFile { filename: name.to_owned(), raw })
}

fn list(dir: &Dir) -> Result<()> {
    let mut names = Vec::new();
    for entry in dir.entries()? {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str() {
            if valid_name(name) && entry.file_type()?.is_file() {
                names.push(name.to_owned());
            }
        }
    }
    names.sort();
    for name in names { println!("{name}"); }
    Ok(())
}

fn confirm(files: &[RunFile]) -> Result<bool> {
    println!("Destination: {ENDPOINT}");
    println!("The complete contents of these files will be sent for administrator review:");
    for f in files { println!("  {} ({} bytes)", f.filename, f.raw.len()); }
    println!("Only submit genuine run JSON. Never submit configs, secrets, or private data.");
    print!("Type SEND to confirm: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim() == "SEND")
}

fn upload(match_id: &str, files: &[RunFile]) -> Result<Receipt> {
    // Read interactively without echo, not from arguments or a config file.
    let token = rpassword::prompt_password("Paste your Octagon upload token: ")?;
    let token = token.trim();
    if !valid_token(token) { return Err("Invalid upload token".into()); }
    let client = Client::builder()
        .https_only(true).redirect(Policy::none()).no_proxy()
        .timeout(Duration::from_secs(20)).build()?;
    let response = client.post(ENDPOINT).bearer_auth(token)
        .json(&Submission { match_id, files }).send()
        .map_err(|_| "Upload connection failed")?;
    let status = response.status();
    if !status.is_success() { return Err(format!("Upload refused (HTTP {status})").into()); }
    let mut bytes = Vec::new();
    response.take(8193).read_to_end(&mut bytes)?;
    if bytes.len() > 8192 { return Err("Unexpected server response".into()); }
    Ok(serde_json::from_slice(&bytes)?)
}

fn usage() {
    eprintln!("143 Octagon Sync (preview)\n  octagon-sync list <folder>\n  octagon-sync submit <folder> <match-id> <file.json> [file.json ...]\n\nNo automatic scanning/upload. Select only the dedicated run-results folder.");
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, folder] if cmd == "list" => {
            let dir = Dir::open_ambient_dir(folder, ambient_authority())?;
            list(&dir)
        }
        [cmd, folder, match_id, names @ ..] if cmd == "submit" => {
            if !valid_match(match_id) || names.is_empty() || names.len() > MAX_FILES {
                return Err("Provide a match ID and 1–10 JSON filenames".into());
            }
            let dir = Dir::open_ambient_dir(folder, ambient_authority())?;
            let mut files = Vec::new();
            let mut total = 0;
            for name in names {
                if files.iter().any(|f: &RunFile| &f.filename == name) { continue; }
                let file = read_run(&dir, name)?;
                total += file.raw.len();
                if total > MAX_BATCH { return Err("Batch exceeds 512 KiB".into()); }
                files.push(file);
            }
            if !confirm(&files)? { println!("Canceled; nothing sent."); return Ok(()); }
            let receipt = upload(match_id, &files)?;
            println!("Pending review: {}. Duplicates: {}.", receipt.pending, receipt.duplicates);
            println!("Upload alone does not award points. Check My Fight for review status.");
            Ok(())
        }
        [cmd] if cmd == "--help" || cmd == "-h" => { usage(); Ok(()) }
        _ => { usage(); Err("Invalid arguments".into()) }
    }
}

fn main() {
    if let Err(e) = run() { eprintln!("Error: {e}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filename_scope() {
        for bad in ["../x.json", "a/b.json", "a\\b.json", "C:x.json", "x.txt", "x\n.json", "/x.json", "x.json:stream"] {
            assert!(!valid_name(bad), "accepted {bad:?}");
        }
        assert!(valid_name("run-01.JSON"));
    }
    #[test]
    fn json_shape() {
        assert!(valid_json("{\"fixture\":1}"));
        assert!(valid_json("\u{feff}[]"));
        assert!(!valid_json("null"));
        assert!(!valid_json("{invalid}"));
        assert!(!valid_json("\"text\""));
    }
    #[test]
    fn identity_validation() {
        assert!(valid_match("0123-abcd"));
        assert!(!valid_match("../id"));
        assert!(valid_token(&"ab".repeat(32)));
        assert!(!valid_token(&"AB".repeat(32)));
    }
}
