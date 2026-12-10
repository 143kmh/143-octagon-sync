//! Bounded Steam installation discovery. Does not read any run JSON.
use cap_std::{ambient_authority, fs::Dir};
use std::{env, fs, io::Read, path::{Path, PathBuf}};

const NORMAL: &str = "Trainer/Statistics/Normal";
const VDF_LIMIT: u64 = 512 * 1024;
const LIBRARY_LIMIT: usize = 64;

pub(crate) fn canonical_normal(path: &Path) -> Option<PathBuf> {
    let canonical = fs::canonicalize(path).ok()?;
    (canonical.ends_with(NORMAL) && canonical.is_dir()).then_some(canonical)
}

fn add(out: &mut Vec<PathBuf>, path: PathBuf) {
    if !out.contains(&path) { out.push(path); }
}

fn candidate(base: &Path, suffix: &str, out: &mut Vec<PathBuf>) {
    if let Some(path) = canonical_normal(&base.join(suffix)) {
        if path.starts_with(base) { add(out, path); }
    }
}

fn game_candidates(apps: &Path, out: &mut Vec<PathBuf>) {
    for suffix in ["common/Aimbeast/Aimbeast/Trainer/Statistics/Normal",
                   "common/Aimbeast/Trainer/Statistics/Normal"] {
        candidate(apps, suffix, out);
    }
}

fn library_config(apps: &Path) -> Vec<PathBuf> {
    let Ok(dir) = Dir::open_ambient_dir(apps, ambient_authority()) else { return vec![]; };
    let name = "libraryfolders.vdf";
    if !dir.symlink_metadata(name).is_ok_and(|m| m.is_file() && m.len() <= VDF_LIMIT) {
        return vec![];
    }
    let Ok(file) = dir.open(name) else { return vec![]; };
    let mut raw = String::new();
    if file.take(VDF_LIMIT + 1).read_to_string(&mut raw).is_err() || raw.len() as u64 > VDF_LIMIT {
        return vec![];
    }
    steam_library_paths(&raw)
}

/// Accept Steam, a Steam library root, steamapps, Aimbeast, or the Normal
/// directory itself. Discovery is not recursive and never reads run history.
pub(crate) fn find_from(input: &Path) -> Vec<PathBuf> {
    let Ok(root) = fs::canonicalize(input) else { return vec![]; };
    if let Some(direct) = canonical_normal(&root) { return vec![direct]; }
    let mut out = Vec::new();
    if root.file_name().is_some_and(|n| n == "Aimbeast") {
        candidate(&root, "Aimbeast/Trainer/Statistics/Normal", &mut out);
        candidate(&root, NORMAL, &mut out);
        return out;
    }
    let apps = if root.file_name().is_some_and(|n| n == "steamapps") { root }
        else if let Ok(p) = fs::canonicalize(root.join("steamapps")) { p }
        else { return out; };
    game_candidates(&apps, &mut out);
    for lib in library_config(&apps) {
        if let Ok(other_apps) = fs::canonicalize(lib.join("steamapps")) {
            game_candidates(&other_apps, &mut out);
        }
    }
    out
}

#[cfg(windows)]
fn default_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
        if let Some(root) = env::var_os(var) { add(&mut out, PathBuf::from(root).join("Steam")); }
    }
    out
}

#[cfg(not(windows))]
fn default_roots() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(data) = env::var_os("XDG_DATA_HOME") {
        add(&mut out, PathBuf::from(data).join("Steam"));
    }
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        for suffix in [".local/share/Steam", ".steam/root", ".steam/steam",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
            ".var/app/com.valvesoftware.Steam/.steam/steam"] {
            add(&mut out, home.join(suffix));
        }
    }
    out
}

pub(crate) fn discover() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in default_roots() {
        for path in find_from(&root) { add(&mut out, path); }
    }
    out
}

enum Token { Text(String), Open, Close }

fn tokenize(raw: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut chars = raw.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() { if c == '\n' { break; } }
            }
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('\\' | '"') => s.push(c),
                            '\0' | '\n' | '\r' => return None,
                            c => { s.push('\\'); s.push(c); }
                        },
                        '\0' | '\r' | '\n' => return None,
                        c => s.push(c),
                    }
                }
                out.push(Token::Text(s));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn end(tokens: &[Token], start: usize) -> Option<usize> {
    let mut depth = 1;
    for (i, token) in tokens.iter().enumerate().skip(start) {
        match token {
            Token::Open => { depth += 1; if depth > 8 { return None; } }
            Token::Close => { depth -= 1; if depth == 0 { return Some(i); } }
            Token::Text(_) => {}
        }
    }
    None
}

fn direct_path(tokens: &[Token]) -> Option<&str> {
    let mut i = 0;
    while let Some(Token::Text(key)) = tokens.get(i) {
        match tokens.get(i + 1)? {
            Token::Text(val) if key.eq_ignore_ascii_case("path") => return Some(val),
            Token::Text(_) => i += 2,
            Token::Open => i = end(tokens, i + 2)? + 1,
            Token::Close => return None,
        }
    }
    None
}

fn valid_library_root(path: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|part| matches!(part, std::path::Component::ParentDir)) {
        return false;
    }
    // Do not initiate a network connection to a UNC host from a VDF entry.
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    { true }
}

fn steam_library_paths(raw: &str) -> Vec<PathBuf> {
    let Some(tokens) = tokenize(raw) else { return vec![]; };
    let [Token::Text(header), Token::Open, list @ .., Token::Close] = &tokens[..] else { return vec![]; };
    if !header.eq_ignore_ascii_case("libraryfolders") { return vec![]; }
    let mut out = Vec::new();
    let mut i = 0;
    while i < list.len() && out.len() < LIBRARY_LIMIT {
        let Some(Token::Text(key)) = list.get(i) else { return vec![]; };
        let numeric = !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit());
        let path = match list.get(i + 1) {
            Some(Token::Text(p)) => { i += 2; Some(p.as_str()) }
            Some(Token::Open) => {
                let Some(last) = end(list, i + 2) else { return vec![]; };
                let p = direct_path(&list[i + 2..last]); i = last + 1; p
            }
            _ => return vec![],
        };
        if let Some(p) = path.filter(|p| numeric && valid_library_root(Path::new(p))) {
            add(&mut out, PathBuf::from(p));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = env::temp_dir().join(format!("octagon-discovery-{}-{}",
                std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn steam(&self, name: &str) -> PathBuf {
            let path = self.0.join(name).join("steamapps/common/Aimbeast/Aimbeast").join(NORMAL);
            fs::create_dir_all(&path).unwrap();
            canonical_normal(&path).unwrap()
        }
    }
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn resolves_supported_roots_without_walking_or_ranked() {
        let t = Temp::new();
        let target = t.steam("Steam");
        for suffix in ["Steam", "Steam/steamapps", "Steam/steamapps/common/Aimbeast",
                       "Steam/steamapps/common/Aimbeast/Aimbeast",
                       "Steam/steamapps/common/Aimbeast/Aimbeast/Trainer/Statistics/Normal"] {
            assert_eq!(find_from(&t.0.join(suffix)), vec![target.clone()]);
        }
        let ranked = target.parent().unwrap().join("Ranked");
        fs::create_dir(&ranked).unwrap();
        assert!(find_from(&ranked).is_empty());
        assert!(find_from(&t.0).is_empty());
    }

    #[test]
    fn modern_legacy_library_entries_and_malformed_bounds() {
        let t = Temp::new();
        let first = t.steam("Steam");
        let second = t.steam("Library with space");
        let lib = t.0.join("Library with space").display().to_string()
            .replace('\\', "\\\\").replace('"', "\\\"");
        let cfg = t.0.join("Steam/steamapps/libraryfolders.vdf");
        fs::write(&cfg, format!(
            "\u{feff}// Steam libraries\n\"libraryfolders\" {{ \"0\" {{ \"apps\" {{ \"path\" \"relative/bogus\" }} \"path\" \"{lib}\" }} \"1\" \"{lib}\" \"2\" \"relative\" }}"
        )).unwrap();
        assert_eq!(find_from(&t.0.join("Steam")), vec![first.clone(), second]);
        fs::write(&cfg, "\"libraryfolders\" { \"0\" { \"path\" \"unterminated").unwrap();
        assert_eq!(find_from(&t.0.join("Steam")), vec![first.clone()]);
        fs::write(&cfg, " ".repeat(VDF_LIMIT as usize+1)).unwrap();
        assert_eq!(find_from(&t.0.join("Steam")), vec![first]);
    }

    #[cfg(unix)]
    #[test]
    fn discovered_candidate_cannot_escape_library() {
        let t = Temp::new();
        let first = t.steam("Steam");
        let second = t.steam("Other");
        fs::remove_dir(&first).unwrap();
        std::os::unix::fs::symlink(second, first).unwrap();
        assert!(find_from(&t.0.join("Steam")).is_empty());
    }
}
