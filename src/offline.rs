//! Optional UE4SS integration. No game process access from the desktop client.
use super::{request, AtomicBool, Client, Duration, Fight, Manifest, Ordering, Policy, Result, SyncSignal};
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
// Keep the existing decimal .pos for downgrade compatibility. A companion receipt
// binds that offset to the bytes actually processed, not a later reread of the file.
// Two generations cover an exit between the two atomic file replacements.
#[derive(Clone,serde::Serialize,serde::Deserialize)]
struct RowWitness {start:u64,end:u64,digest:String}
#[derive(serde::Serialize,serde::Deserialize)]
struct WitnessPair {latest:RowWitness, prior:Option<RowWitness>, legacy_origin:Option<u64>}
fn checkpoint_write(dir:&Path,name:&str,value:&str)->Result<()>{
    let mut tmp=tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(value.as_bytes())?;tmp.as_file().sync_all()?;
    tmp.persist(dir.join(name))?;
    #[cfg(unix)] {fs::File::open(dir)?.sync_all()?;}
    Ok(())
}
fn witness_at(dir:&Path,key:&str,pos:u64,file:&mut fs::File)->Result<Option<RowWitness>> {
    let receipt=dir.join(format!("{key}.anchor"));
    if pos==0||!receipt.try_exists()? {return Ok(None);} // existing v0.2.4 numeric-only cursor
    let error="Journal checkpoint does not match the saved runs; stop Sync and keep both files for manual review.";
    if !regular(&receipt)||receipt.metadata()?.len()>1024{return Err(error.into());}
    let pair:WitnessPair=serde_json::from_slice(&fs::read(receipt)?).map_err(|_|error)?;
    if pair.prior.is_none()&&pair.legacy_origin==Some(pos)&&pair.latest.end>pos{return Ok(None);}
    let Some(mark)=std::iter::once(pair.latest).chain(pair.prior).find(|w|w.end==pos)
        else{return Err(error.into());};
    let n=mark.end.checked_sub(mark.start).filter(|&n|n>0&&n<=1024*1024+8192).ok_or(error)?;
    if file.metadata()?.len()<pos || mark.digest.len()!=64{return Err(error.into());}
    file.seek(SeekFrom::Start(mark.start))?;
    let mut hash=Sha256::new();let count=std::io::copy(&mut file.take(n),&mut hash)?;
    if count!=n||format!("{:x}",hash.finalize())!=mark.digest{return Err(error.into());}
    Ok(Some(mark))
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
                && matches!(ext, "runs" | "pos" | "card" | "anchor")
            {
                if ext=="runs" {
                    let pos=offset(&dir,key)?;
                    if pos!=entry.metadata()?.len(){return Err("Unsent runs remain. Mod kept.".into());}
                    witness_at(&dir,key,pos,&mut fs::File::open(entry.path())?)?;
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
    let mut pos = offset(dir, key)?;
    let mut file = fs::File::open(file)?;
    let prior=witness_at(dir,key,pos,&mut file)?;
    if file.metadata()?.len()<pos {
        // The journal was truncated (e.g. game restored a backup). Re-read
        // from zero; the idempotency key derives from the original line.
        pos=0;
        replace(dir,&format!("{key}.pos"),"0")?;
    }
    file.seek(SeekFrom::Start(pos))?;
    let mut line = Vec::new();
    let mut reader=BufReader::new(file);
    (&mut reader).take(2048).read_until(b'\n', &mut line)?;
    let mut consumed=line.len() as u64;
    let mut witness_hash=Sha256::new();witness_hash.update(&line);
    if !line.ends_with(b"\n") {
        if line.len()<2048{return Ok(None);}
        // The old 2 KiB read retried the same corrupt line forever and
        // blocked every valid run behind it. Skip only a *complete* record.
        // Bound both allocation and work; an unfinished large record is not
        // acknowledged and must never be interpreted as a second record.
        let mut found=false;
        while consumed<1024*1024 {
            let buf=reader.fill_buf()?;
            if buf.is_empty(){return Ok(None);}
            let take=buf.iter().position(|&b|b==b'\n').map(|n|{found=true;n+1}).unwrap_or(buf.len());
            witness_hash.update(&buf[..take]);reader.consume(take);
            consumed+=take as u64;
            if found{break;}
        }
        if !found{return Err("Oversized damaged journal entry; preserve the journal for repair".into());}
        line.clear(); // invalid: advances to the next real record, never uploaded
    }
    let status = if let Some(body) = std::str::from_utf8(&line).ok().and_then(|text|payload(f,key,text)) {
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
    let end=pos.checked_add(consumed).ok_or("Journal cursor overflow")?;
    let latest=RowWitness{start:pos,end,digest:format!("{:x}",witness_hash.finalize())};
    let legacy_origin=(prior.is_none()&&pos>0).then_some(pos);
    checkpoint_write(dir,&format!("{key}.anchor"),&serde_json::to_string(&WitnessPair{latest,prior,legacy_origin})?)?;
    checkpoint_write(dir,&format!("{key}.pos"),&end.to_string())?;
    Ok(Some(status))
}
/// Exact count of complete journal entries still waiting for a receipt. A big
/// backlog reports unknown instead of repeatedly allocating/scanning megabytes.
#[derive(Default)]
struct JournalMeter { last:Option<(String,u64,u64,Option<usize>)> }
impl JournalMeter{
    fn pending(&mut self,dir:&Path,key:&str)->Result<Option<usize>>{
        let path=dir.join(format!("{key}.runs"));
        if !path.try_exists()? {return Ok(Some(0));}
        if !regular(&path){return Err("Expected regular run journal".into());}
        let mut file=fs::File::open(&path)?;
        let size=file.metadata()?.len();
        let old=offset(dir,key)?;
        let pos=if old>size{0}else{old};
        if let Some((k,p,s,n))=&self.last{if k==key&&*p==pos&&*s==size{return Ok(*n);}}
        let len=size-pos;
        let count=if len>256*1024 {None} else {
            file.seek(SeekFrom::Start(pos))?;
            let mut bytes=Vec::with_capacity(len as usize);
            file.take(len).read_to_end(&mut bytes)?;
            Some(bytes.iter().filter(|&&b|b==b'\n').count())
        };
        self.last=Some((key.to_owned(),pos,size,count));
        Ok(count)
    }
}
fn connection_result<T>(r:Result<T>,down:&mut bool,signal:&mut impl FnMut(SyncSignal))->Result<T>{
    if r.is_ok()&&*down{*down=false;signal(SyncSignal::ConnectionRestored);}
    if let Err(e)=&r {
        let s=e.to_string();
        if !*down && (s.contains("Connection failed")||s.contains("server reply")||s.starts_with("HTTP 5")||s.starts_with("HTTP 408")||s.starts_with("HTTP 429")){
            *down=true;signal(SyncSignal::ConnectionLost);
        }
    }
    r
}
pub fn watch(
    root: &Path,
    token: &str,
    stop: &AtomicBool,
    mut log: impl FnMut(String),
    mut update: impl FnMut(&Manifest),
    mut signal: impl FnMut(SyncSignal),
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
    let mut meter=JournalMeter::default();
    let mut last_count:Option<Option<usize>>=None;
    let mut down=false;
    while !stop.load(Ordering::Relaxed) {
        let tick = (|| -> Result<()> {
            if Instant::now() >= refresh {
                let m: Manifest = connection_result(request(
                    &client,
                    token,
                    &json!({"action":"manifest","mod":true,"historyBoards":["Normal","Ranked"],"v2":true}),
                ),&mut down,&mut signal)?;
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
                    if last_count!=Some(None){signal(SyncSignal::Queue{pending:None});last_count=Some(None);}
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
                let count=meter.pending(&session.0,&key)?;
                if last_count!=Some(count){signal(SyncSignal::Queue{pending:count});last_count=Some(count);}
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
                    let reply: Value = connection_result(request(&client,token,body),&mut down,&mut signal)?;
                    if matches!(reply["state"].as_str(),Some("COUNTED"|"PENDING"|"ACCEPTED"))
                        &&reply["duplicate"]!=true {signal(SyncSignal::ResultSent);}
                    if reply["state"] == "PENDING" {
                        pending.insert(index, score);
                    }
                    Ok(reply)
                })? {
                    log(msg.clone());
                    status = msg;
                    let count=meter.pending(&session.0,&key)?;
                    if last_count!=Some(count){signal(SyncSignal::Queue{pending:count});last_count=Some(count);}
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
                if e.to_string().starts_with("Journal checkpoint"){
                    status="REVIEW".into();if last_count!=Some(None){signal(SyncSignal::Queue{pending:None});last_count=Some(None);}
                }else{status = "RETRY".into();}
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

#[cfg(test)]
mod journal_recovery_tests {
    use super::*;
    fn f()->Fight{serde_json::from_value(json!({"id":"m","week":1,"state":"LIVE","cutoff":"2099-01-01","opponents":[],"scenarios":[{"scenarioId":"11","revision":1,"slot":1,"name":"test","score":null,"baseline":false}]})).unwrap()}
    const RUN:&str="1797000000\t1\t11\t1\t1\tranked\t100\t6\tTest\n";
    #[test]
    fn complete_oversize_row_no_longer_blocks_next_run() {
        let tmp=tempfile::tempdir().unwrap(); let key="test";
        let path=tmp.path().join("test.runs");
        fs::write(&path,format!("{}\n{RUN}", "x".repeat(4000))).unwrap();
        let mut counter=JournalMeter::default();
        assert_eq!(counter.pending(tmp.path(),key).unwrap(),Some(2));
        assert_eq!(send_next(tmp.path(),&f(),key,|_|panic!("corrupt row not sent")).unwrap().as_deref(),Some("SKIPPED STALE OR INVALID RUN"));
        assert_eq!(counter.pending(tmp.path(),key).unwrap(),Some(1));
        send_next(tmp.path(),&f(),key,|p|{assert_eq!(p["score"],"100");Ok(json!({"state":"COUNTED"}))}).unwrap();
        assert_eq!(counter.pending(tmp.path(),key).unwrap(),Some(0));
    }
    #[test]
    fn truncated_journal_recovers_and_does_not_consume_partial_line() {
        let tmp=tempfile::tempdir().unwrap();let key="t";let path=tmp.path().join("t.runs");
        fs::write(&path,RUN.trim_end()).unwrap();fs::write(tmp.path().join("t.pos"),"10000").unwrap();
        assert_eq!(send_next(tmp.path(),&f(),key,|_|panic!()).unwrap(),None);
        assert_eq!(offset(tmp.path(),key).unwrap(),0);
        fs::write(&path,RUN).unwrap();
        assert!(send_next(tmp.path(),&f(),key,|_|Ok(json!({"state":"COUNTED"}))).unwrap().is_some());
        assert_eq!(offset(tmp.path(),key).unwrap(),RUN.len() as u64);
    }
}

#[cfg(test)]
mod journal_cursor_binding_tests {
    use super::*;
    fn fight()->Fight{serde_json::from_value(json!({"id":"m","week":1,"state":"LIVE","cutoff":"2099","opponents":[],"scenarios":[{"scenarioId":"11","revision":1,"slot":1,"name":"test","score":null,"baseline":false}]})).unwrap()}
    const LINE:&str="1797000000\t1\t11\t1\t1\tranked\t100\t6\tTest\n";
    #[test]
    fn equal_length_rewrite_cannot_silently_look_fully_delivered_or_be_uninstalled(){
        let tmp=tempfile::tempdir().unwrap();let root=tmp.path();fs::create_dir(root.join("Mods")).unwrap();fs::write(root.join("Mods/mods.txt"),"").unwrap();
        install(root).unwrap();let dir=installed(root).unwrap();let k=hash("fixture");let runs=dir.join(format!("{k}.runs"));
        fs::write(&runs,LINE).unwrap();send_next(&dir,&fight(),&k,|_|Ok(json!({"state":"COUNTED"}))).unwrap();
        let changed=LINE.replace("\t100\t","\t999\t");fs::write(&runs,&changed).unwrap();
        let res=send_next(&dir,&fight(),&k,|_|panic!("never upload replacement automatically"));
        assert!(res.is_err(),"rewritten unseen row must not appear drained");
        assert!(remove(root).is_err());assert_eq!(fs::read_to_string(&runs).unwrap(),changed);
    }
    #[test]
    fn interrupted_persistence_retries_from_old_pos_without_skipping_a_record(){
        let t=tempfile::tempdir().unwrap();let k="fixture";let runs=t.path().join("fixture.runs");
        let second=LINE.replace("\t100\t","\t222\t");
        fs::write(&runs,format!("{LINE}{second}")).unwrap();
        send_next(t.path(),&fight(),k,|_|Ok(json!({"state":"COUNTED"}))).unwrap();
        let mut id=Value::Null;
        send_next(t.path(),&fight(),k,|r|{id=r["runId"].clone();Ok(json!({"state":"COUNTED"}))}).unwrap();
        // The new anchor was committed, but the old decimal offset is still on disk.
        fs::write(t.path().join("fixture.pos"),LINE.len().to_string()).unwrap();
        send_next(t.path(),&fight(),k,|r|{assert_eq!(r["runId"],id);Ok(json!({"state":"COUNTED","duplicate":true}))}).unwrap();
        assert!(send_next(t.path(),&fight(),k,|_|panic!()).unwrap().is_none());
    }
    #[test]
    fn legacy_cursor_is_not_backfilled_or_discarded_during_upgrade(){
        let t=tempfile::tempdir().unwrap();let k="fixture";let runs=t.path().join("fixture.runs");
        let second=LINE.replace("\t100\t","\t222\t");fs::write(&runs,format!("{LINE}{second}")).unwrap();
        fs::write(t.path().join("fixture.pos"),LINE.len().to_string()).unwrap();
        send_next(t.path(),&fight(),k,|r|{assert_eq!(r["score"],"222");Ok(json!({"state":"COUNTED"}))}).unwrap();
        // Crash on first upgraded write, before moving the numeric legacy cursor.
        fs::write(t.path().join("fixture.pos"),LINE.len().to_string()).unwrap();
        send_next(t.path(),&fight(),k,|r|{assert_eq!(r["score"],"222");Ok(json!({"state":"COUNTED","duplicate":true}))}).unwrap();
    }

}
