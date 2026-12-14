//! Optional UE4SS integration. No game process access from the desktop client.
use super::{request, AtomicBool, Client, Duration, Fight, Manifest, Ordering, Policy, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn regular(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}
fn replace(dir: &Path, name: &str, data: &str) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(data.as_bytes())?;
    f.persist(dir.join(name))?;
    Ok(())
}
fn location(root: &Path) -> Result<PathBuf> {
    let base = root.canonicalize()?.join("Mods");
    if !regular(&base.join("mods.txt"))
        || base.canonicalize()? != base
        || base
            .components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case("steamapps"))
    {
        return Err("Select ue4ss of a separate Play Offline copy outside steamapps.".into());
    }
    let dir = base.join("OctagonLite");
    for path in [&dir, &dir.join("Scripts")] {
        if path.try_exists()? && path.canonicalize()? != *path {
            return Err("Linked mod directories are unsupported.".into());
        }
    }
    Ok(dir)
}
fn source(dir: &Path) -> Result<String> {
    let path = dir
        .to_str()
        .ok_or("Invalid path")?
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    if path.starts_with("UNC/") || path.chars().any(char::is_control) {
        return Err("Use a local game folder.".into());
    }
    Ok(include_str!("octagon.lua").replace("__OCTAGON_DIR__", &serde_json::to_string(&path)?))
}
fn installed(root: &Path) -> Result<PathBuf> {
    let dir = location(root)?;
    let script = dir.join("Scripts/main.lua");
    if !regular(&script)
        || !regular(&dir.join("enabled.txt"))
        || fs::read_to_string(script)? != source(&dir)?
    {
        return Err(
            "Install the bundled mod first. Existing custom scripts will not be overwritten."
                .into(),
        );
    }
    Ok(dir)
}
pub fn install(root: &Path) -> Result<()> {
    let dir = location(root)?;
    if dir.try_exists()? {
        installed(root)?;
        return Ok(());
    }
    let code = source(&dir)?;
    let tmp = tempfile::tempdir_in(dir.parent().unwrap())?;
    fs::create_dir(tmp.path().join("Scripts"))?;
    fs::write(tmp.path().join("Scripts/main.lua"), code)?;
    fs::write(tmp.path().join("enabled.txt"), "")?;
    fs::rename(tmp.path(), dir)?;
    Ok(())
}
fn offset(dir: &Path, key: &str) -> Result<u64> {
    let p = dir.join(format!("{key}.pos"));
    if !p.try_exists()? {
        return Ok(0);
    }
    if !regular(&p) || fs::metadata(&p)?.len() > 20 {
        return Err("Invalid journal cursor".into());
    }
    Ok(fs::read_to_string(p)?.parse()?)
}
pub fn remove(root: &Path) -> Result<()> {
    let dir = installed(root)?;
    let mut files = vec![];
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !regular(&entry.path()) {
            continue;
        }
        if let Some((key, ext)) = name.split_once('.') {
            if key.len() == 64
                && key.bytes().all(|v| v.is_ascii_hexdigit())
                && matches!(ext, "runs" | "pos" | "card")
            {
                if ext == "runs" && offset(&dir, key)? != entry.metadata()?.len() {
                    return Err("Unsent runs remain. Mod kept.".into());
                }
                files.push(entry.path());
            }
        }
    }
    fs::remove_file(dir.join("enabled.txt"))?;
    fs::remove_file(dir.join("Scripts/main.lua"))?;
    for f in files {
        fs::remove_file(f)?
    }
    for n in ["active.txt", "status.txt"] {
        let _ = fs::remove_file(dir.join(n));
    }
    let _ = fs::remove_dir(dir.join("Scripts"));
    let _ = fs::remove_dir(dir);
    Ok(())
}
struct Session(PathBuf);
impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("active.txt"));
        let _ = self.status("OFFLINE");
    }
}
impl Session {
    fn status(&self, msg: &str) -> Result<()> {
        replace(&self.0, "status.txt", &format!("{} {msg}", now()))
    }
    fn arm(&self, f: &Fight, key: &str) -> Result<()> {
        let mut data = format!("{} {key}\n", now());
        for task in &f.scenarios {
            if let (Some(id), Some(rev)) = (&task.scenario_id, task.revision) {
                if !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) {
                    data += &format!("{id} {} {rev}\n", task.slot);
                }
            }
        }
        replace(&self.0, "active.txt", &data)
    }
}
fn payload(f: &Fight, key: &str, line: &str) -> Option<Value> {
    let a: Vec<_> = line
        .trim_end_matches(['\r', '\n'])
        .splitn(9, '\t')
        .collect();
    if a.len() != 9 {
        return None;
    }
    let slot = a[3].parse::<u8>().ok()?;
    let revision = a[4].parse::<u32>().ok()?;
    let v2=f.id=="octagon-v2";
    if a[2].is_empty()||a[2].len()>20||!a[2].bytes().all(|b|b.is_ascii_digit()){return None;}
    let task = f.scenarios.iter().find(|t| {
        t.slot == slot && t.revision == Some(revision) && t.scenario_id.as_deref() == Some(a[2])
    });
    if !v2&&task.is_none(){return None;}
    let score = a[6].parse::<f64>().ok()?;
    if !score.is_finite() || score <= 0.0 || !matches!(a[5], "normal" | "ranked") {
        return None;
    }
    if f.mod_policy.as_deref() == Some("PENDING")
        && task.and_then(|t|t.score.as_ref())
            .and_then(|v| v.parse::<f64>().ok())
            .is_some_and(|v| v >= score)
    {
        return None;
    }
    Some(
        json!({"action":if v2{"v2ModRun"}else{"modRun"},"matchId":f.id,"slot":slot,"revision":revision,"scenarioId":a[2],"playMode":a[5],"score":a[6],"seconds":a[7].parse::<u32>().ok()?,"endedAt":a[0].parse::<u64>().ok()?,"name":a[8],"runId":hash(&format!("{key}.runs{line}"))}),
    )
}
fn send_next(
    dir: &Path,
    f: &Fight,
    key: &str,
    send: impl FnOnce(&Value) -> Result<Value>,
) -> Result<Option<String>> {
    let file = dir.join(format!("{key}.runs"));
    if !file.try_exists()? {
        return Ok(None);
    }
    if !regular(&file) {
        return Err("Expected regular run journal".into());
    }
    let pos = offset(dir, key)?;
    let mut file = fs::File::open(file)?;
    file.seek(SeekFrom::Start(pos))?;
    let mut line = Vec::new();
    BufReader::new(file.take(2048)).read_until(b'\n', &mut line)?;
    if !line.ends_with(b"\n") {
        return Ok(None);
    }
    let status = if let Some(body) = payload(f, key, &String::from_utf8_lossy(&line)) {
        match send(&body) {
            Ok(reply) => {
                let state = reply["state"].as_str().ok_or("Missing receipt")?;
                if !matches!(
                    state,
                    "COUNTED" | "PENDING" | "SKIPPED" | "ACCEPTED" | "VOID" | "REJECTED"
                ) {
                    return Err("Unknown receipt".into());
                }
                format!("{} {}", state, body["score"].as_str().unwrap_or_default())
            }
            Err(e)
                if e.to_string().starts_with("HTTP 422")
                    || e.to_string().starts_with("HTTP 409") =>
            {
                format!("REJECTED {e}")
            }
            Err(e) => return Err(e),
        }
    } else {
        "SKIPPED STALE OR INVALID RUN".into()
    };
    replace(
        dir,
        &format!("{key}.pos"),
        &(pos + line.len() as u64).to_string(),
    )?;
    Ok(Some(status))
}
pub fn watch(
    root: &Path,
    token: &str,
    stop: &AtomicBool,
    mut log: impl FnMut(String),
    mut update: impl FnMut(&Manifest),
) -> Result<()> {
    let session = Session(installed(root)?);
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(12))
        .build()?;
    let mut card = None;
    let mut pending = std::collections::HashMap::<(String, u64, u64), f64>::new();
    let mut refresh = Instant::now();
    let mut arm_due=Instant::now();
    let mut status_due=Instant::now();
    let mut last_status=String::new();
    let mut status = "READY".to_owned();
    while !stop.load(Ordering::Relaxed) {
        let tick = (|| -> Result<()> {
            if Instant::now() >= refresh {
                let m: Manifest = request(
                    &client,
                    token,
                    &json!({"action":"manifest","mod":true,"historyBoards":["Normal","Ranked"],"v2":true}),
                )?;
                update(&m);
                let next=m.v2_mod.or(m.fight);
                if let Some(f) = &next {
                    if !matches!(f.mod_policy.as_deref(), Some("COUNTED" | "PENDING")) {
                        let _ = fs::remove_file(session.0.join("active.txt"));
                        card = None;
                        return Err("Server does not support mod results.".into());
                    }
                } else {
                    let _ = fs::remove_file(session.0.join("active.txt"));
                    status = "WAITING".into();
                }
                card = next;
                refresh = Instant::now() + Duration::from_secs(15);
                arm_due=Instant::now();
                if (status == "RETRY" || status == "WAITING") && card.is_some() {
                    status = "READY".into()
                }
            }
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            if let Some(f) = &card {
                let key = hash(&format!("{}:{}", hash(token), f.id));
                if Instant::now()>=arm_due{session.arm(f, &key)?;arm_due=Instant::now()+Duration::from_secs(15);}
                if let Some(msg) = send_next(&session.0, f, &key, |body| {
                    let index = (
                        key.clone(),
                        body["slot"].as_u64().unwrap(),
                        body["revision"].as_u64().unwrap(),
                    );
                    let score = body["score"].as_str().unwrap().parse::<f64>()?;
                    if f.mod_policy.as_deref() == Some("PENDING")
                        && pending.get(&index).is_some_and(|&best| best >= score)
                    {
                        return Ok(json!({"state":"SKIPPED"}));
                    }
                    let reply: Value = request(&client, token, body)?;
                    if reply["state"] == "PENDING" {
                        pending.insert(index, score);
                    }
                    Ok(reply)
                })? {
                    log(msg.clone());
                    status = msg;
                }
            }
            if status!=last_status||Instant::now()>=status_due{
                session.status(&status)?;last_status=status.clone();status_due=Instant::now()+Duration::from_secs(10);
            }
            Ok(())
        })();
        let delay = match tick {
            Ok(()) => 1,
            Err(e) if e.to_string().starts_with("HTTP 401") => {
                return Err("Token expired or revoked".into())
            }
            Err(e) => {
                log(format!("Offline mode: {e}. Retrying."));
                status = "RETRY".into();
                session.status(&status)?;
                if e.to_string().starts_with("HTTP 429") {
                    65
                } else {
                    15
                }
            }
        };
        for i in 0..delay * 4 {
            if i % 60 == 0 && i > 0 {
                if let Some(f) = &card {
                    session.arm(f, &hash(&format!("{}:{}", hash(token), f.id)))?;
                    session.status(&status)?;
                }
            }
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fight() -> Fight {
        serde_json::from_value(json!({"id":"f","week":1,"state":"ACTIVE","cutoff":"2026-12-18","modPolicy":"COUNTED","opponents":[],"scenarios":[{"name":"Switch","slot":3,"revision":2,"scenarioId":"3043777941","score":"900","baseline":true}]})).unwrap()
    }
    const LINE: &str = "1797000000\t1\t3043777941\t3\t2\tnormal\t990\t60\tSwitch\n";
    fn root() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("Mods")).unwrap();
        fs::write(root.path().join("Mods/mods.txt"), "").unwrap();
        root
    }
    #[test]
    fn scoped_install_and_removal() {
        let temp = root();
        let root = temp.path();
        install(root).unwrap();
        install(root).unwrap();
        let dir = installed(root).unwrap();
        fs::write(dir.join("mine.txt"), "mine").unwrap();
        fs::write(dir.join("Scripts/main.lua"), "changed").unwrap();
        assert!(remove(root).is_err());
        assert!(install(root).is_err());
        fs::write(dir.join("Scripts/main.lua"), source(&dir).unwrap()).unwrap();
        remove(root).unwrap();
        assert!(dir.join("mine.txt").exists());
        assert!(root.join("Mods/mods.txt").exists())
    }
    #[test]
    fn no_steam_install() {
        let temp = root();
        let p = temp.path().join("SteamApps/ue4ss");
        fs::create_dir_all(p.join("Mods")).unwrap();
        fs::write(p.join("Mods/mods.txt"), "").unwrap();
        assert!(install(&p).is_err());
    }
    #[test]
    fn rejects_wrong_slot_id_revision_and_mode() {
        let f = fight();
        let body = payload(&f, "key", LINE).unwrap();
        assert_eq!(body["score"], "990");
        assert_eq!(body["seconds"], 60);
        for bad in [
            LINE.replace("3043777941", "3043777942"),
            LINE.replace("\t3\t", "\t1\t"),
            LINE.replace("\t2\t", "\t1\t"),
            LINE.replace("normal", "practice"),
        ] {
            assert!(payload(&f, "key", &bad).is_none());
        }
    }
    #[test]
    fn retry_same_run_preserve_partial_and_pending() {
        let temp = root();
        let root = temp.path();
        install(root).unwrap();
        let dir = installed(root).unwrap();
        let key = hash("key");
        let runs = dir.join(format!("{key}.runs"));
        let f = fight();
        fs::write(&runs, LINE.trim_end()).unwrap();
        assert!(send_next(&dir, &f, &key, |_| panic!()).unwrap().is_none());
        fs::write(&runs, LINE).unwrap();
        let mut id = Value::Null;
        assert!(send_next(&dir, &f, &key, |b| {
            id = b["runId"].clone();
            Err("Connection failed".into())
        })
        .is_err());
        assert!(remove(root).is_err());
        let r = send_next(&dir, &f, &key, |b| {
            assert_eq!(id, b["runId"]);
            Ok(json!({"state":"PENDING"}))
        })
        .unwrap();
        assert_eq!(r.as_deref(), Some("PENDING 990"));
        assert!(send_next(&dir, &f, &key, |_| panic!()).unwrap().is_none());
        remove(root).unwrap();
    }
}
