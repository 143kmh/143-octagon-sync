//! User-authorized run synchronization. GUI features are opt-in.
#![cfg_attr(all(windows, feature="gui"), windows_subsystem="windows")]
mod discovery;
mod outbox;
#[cfg(test)] mod watch_regression;
#[cfg(all(windows,feature="gui"))]
mod startup;
#[cfg(feature="gui")]
mod offline;
use std::sync::atomic::{AtomicBool,Ordering};
#[cfg(feature="gui")] mod relay_client;
#[cfg(feature="gui")] mod relay_wire;
#[cfg(feature="gui")] static USE_RELAY:AtomicBool=AtomicBool::new(false);
#[cfg(feature="gui")] static RU_ACTIVE:AtomicBool=AtomicBool::new(false);
#[cfg(any(feature="gui", test))] fn can_retry(code:u16)->bool{matches!(code,403|408|500..=599)}

use cap_std::{ambient_authority, fs::Dir};
use reqwest::{blocking::Client, redirect::Policy};
use serde::{Deserialize, Serialize};
use std::{env, error::Error, io::{self, Read, Write}, path::{Component, Path}, time::{Duration,Instant}};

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

// Validate before transmission, not merely on the server: even an unexpected
// server-listed filename must not cause arbitrary config JSON to leave the PC.
fn normalized_history(raw: &str) -> Option<String> {
    const FIELDS: [&str;10] = ["Date","Score","ExtraScore","Accuracy","CriticalRate",
        "Damage","Kills","TTK","TBK","DistanceTraveled"];
    let Ok(serde_json::Value::Object(obj)) =
        serde_json::from_str::<serde_json::Value>(raw.strip_prefix('\u{feff}').unwrap_or(raw))
        else {return None;};
    if obj.len()!=FIELDS.len(){return None;}
    let Some(dates)=obj.get("Date").and_then(|v|v.as_array()) else{return None;};
    if dates.len()>20000{return None;}
    for date in dates {
        let Some(date)=date.as_str() else{return None;};
        let parts:Vec<_>=date.split('/').collect();
        if parts.len()!=3 || !(1..=2).contains(&parts[0].len()) ||
            !(1..=2).contains(&parts[1].len()) || parts[2].len()!=4 ||
            parts.iter().any(|p| !p.bytes().all(|b|b.is_ascii_digit())) {return None;}
    }
    for field in &FIELDS[1..]{
        let Some(values)=obj.get(*field).and_then(|v|v.as_array()) else{return None;};
        if values.len()!=dates.len() || values.iter().any(|v|v.as_f64().map_or(true,|n|!n.is_finite() || (*field=="Score"&&n<0.0))){return None;}
    }
    // Re-encode the validated object. Duplicate keys, formatting and hidden
    // unvalidated text from the original input cannot be transmitted.
    serde_json::to_string(&obj).ok()
}

fn decode_history(data: Vec<u8>) -> Result<String> {
    if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        let le = data[0] == 0xff;
        let body = &data[2..];
        if body.len() % 2 != 0 { return Err("Truncated UTF-16 file".into()); }
        let units: Vec<u16> = body.chunks_exact(2).map(|c| {
            if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }
        }).collect();
        return Ok(String::from_utf16(&units)?);
    }
    Ok(String::from_utf8(data)?)
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct FileStamp { size: u64, time: cap_std::time::SystemTime }
fn stamp(m: &cap_std::fs::Metadata) -> Option<FileStamp> {
    if !m.is_file() || m.len()>MAX_FILE as u64 {return None;}
    Some(FileStamp{size:m.len(), time:m.modified().ok()?})
}
fn read_raw_run(dir: &Dir, name: &str) -> Result<RunFile> {
    if !valid_name(name) { return Err("Select a direct JSON filename, not a path".into()); }
    let before = dir.symlink_metadata(name)?;
    if !before.is_file() || before.file_type().is_symlink() || before.len() > MAX_FILE as u64 {
        return Err("File must be a regular JSON file, at most 128 KiB; no symlinks".into());
    }
    // All filesystem operations below use the chosen directory capability.
    // Even a path substitution must stay inside that directory.
    let mut file = dir.open(name)?;
    let initial=stamp(&file.metadata()?).ok_or("Not a supported regular file")?;
    if Some(initial)!=stamp(&before){return Err("History file changed while opening".into());}
    let mut data = Vec::new();
    (&mut file).take((MAX_FILE + 1) as u64).read_to_end(&mut data)?;
    if data.len() as u64!=initial.size || stamp(&file.metadata()?)!=Some(initial)
        || stamp(&dir.symlink_metadata(name)?)!=Some(initial) {
        return Err("History file changed while reading; retrying".into());
    }
    if data.len() > MAX_FILE { return Err("File too large".into()); }
    let raw = decode_history(data)?;
    if raw.len() > MAX_FILE { return Err("Decoded file too large".into()); }
    Ok(RunFile { filename: name.to_owned(), raw })
}
fn read_run(dir: &Dir, name: &str) -> Result<RunFile> {
    let file=read_raw_run(dir,name)?;
    if !valid_json(&file.raw) { return Err("Expected a JSON object or array".into()); }
    Ok(file)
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

#[derive(Deserialize, Clone)]
#[serde(rename_all="camelCase")]
struct Profile { nickname:String, elo:Option<i32>, division:Option<String>, status:String, avatar_key:Option<String> }
#[derive(Deserialize, Clone)]
struct Opponent { nickname:String }
#[derive(Deserialize, Clone)]
struct Scenario {
    #[cfg(feature="gui")] #[serde(rename="scenarioId")] scenario_id:Option<String>,
    #[cfg(feature="gui")] revision:Option<u32>, slot:u8, name:String, category:Option<String>, score:Option<String>, baseline:bool }
#[derive(Deserialize, Clone)]
struct Fight {
    #[cfg(feature="gui")] #[serde(rename="modPolicy")] mod_policy:Option<String>, id:String, week:u32, state:String, cutoff:String, opponents:Vec<Opponent>, scenarios:Vec<Scenario> }
#[derive(Deserialize, Clone)]
struct Manifest { profile:Profile, #[serde(rename="match")] fight:Option<Fight>, targets:Vec<Target>, #[serde(rename="v2Targets",default)] v2_targets:Vec<V2Target>, #[serde(rename="v2Mod",default)] v2_mod:Option<Fight>, #[serde(rename="v2Fights",default)] v2_fights:Option<Vec<DisplayFight>> }
#[derive(Deserialize, Clone)]
#[serde(rename_all="camelCase")]
struct DisplayFight { id:String, mode:String, state:String, opponent:String, cutoff:String, finalize_at:String, scenarios:Vec<DisplaySlot> }
#[derive(Deserialize, Clone)]
#[serde(rename_all="camelCase")]
struct DisplaySlot { slot:u32, name:String, play_mode:String, score:Option<String>, opponent_score:Option<String>, cutoff:String }
#[derive(Deserialize, Clone)]
#[serde(rename_all="camelCase")]
struct V2Target { scenario_id:String, board:String, filename:String, window_key:String }
#[derive(Deserialize, Clone)]
struct Target { slot: u8, revision: u32, filename: String, board: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    state:String, new_runs:u32, score:Option<String>,
    #[serde(default,flatten)] review:ReviewFlags,
}
#[derive(Default,Deserialize)]
#[serde(rename_all="camelCase")]
struct ReviewFlags{
    #[serde(default)] review_rows:u32, reason:Option<String>, #[serde(default)] weekly:Vec<WeeklyReceipt>
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct WeeklyReceipt {state:String, #[serde(default)] review_rows:u32}
impl Observation {
    fn needs_review(&self)->bool{
        self.state=="AMBIGUOUS"||self.review.review_rows>0
            ||self.review.reason.as_deref().is_some_and(|r|r.starts_with("HISTORY_"))
            ||self.review.weekly.iter().any(|w|!matches!(w.state.as_str(),"BASELINE"|"UNCHANGED"|"COUNTED"|"OBSERVED")||w.review_rows>0)
    }
}

#[derive(Debug)]
enum PrimaryError {
    Refused(u16),
    #[cfg(feature="gui")] Retryable(u16),
    Connection,
    Reply,
}
impl std::fmt::Display for PrimaryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(s) => write!(f, "HTTP {s}"),
            #[cfg(feature="gui")] Self::Retryable(s) => write!(f, "HTTP {s}"),
            Self::Connection => write!(f, "Connection failed"),
            Self::Reply => write!(f, "Invalid, incomplete or oversized server reply"),
        }
    }
}
impl Error for PrimaryError {}
fn primary_request<T: serde::de::DeserializeOwned>(client: &Client, token: &str,
    body: &serde_json::Value) -> std::result::Result<T, PrimaryError>
{
    let res = client.post(ENDPOINT).bearer_auth(token).json(body).send().map_err(|_| PrimaryError::Connection)?;
    let status = res.status().as_u16();
    if (200..300).contains(&status) {
        let mut bytes = Vec::new();
        if res.take(131073).read_to_end(&mut bytes).is_err() || bytes.len() > 131072 { return Err(PrimaryError::Reply); }
        return serde_json::from_slice(&bytes).map_err(|_| PrimaryError::Reply);
    }
    #[cfg(feature="gui")] {
        let api_json = res.headers().get(reqwest::header::CONTENT_TYPE).and_then(|s| s.to_str().ok())
            .is_some_and(|s| s.starts_with("application/json"));
        if can_retry(status) && (status != 403 || !api_json) { return Err(PrimaryError::Retryable(status)); }
    }
    Err(PrimaryError::Refused(status))
}
#[cfg(feature="gui")]
static RETRY_PRIMARY_AT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
#[cfg(feature="gui")]
fn reset_route() {
    RU_ACTIVE.store(false, Ordering::Relaxed);
    if let Ok(mut next) = RETRY_PRIMARY_AT.lock() { *next = None; }
}
fn request<T: serde::de::DeserializeOwned>(client: &Client, token: &str, body: &serde_json::Value) -> Result<T> {
    #[cfg(feature="gui")]
    if USE_RELAY.load(Ordering::Relaxed) && relay_client::configured() {
        let now = Instant::now();
        let relay_first = RETRY_PRIMARY_AT.lock().ok().and_then(|next| *next).is_some_and(|when| now < when);
        if !relay_first {
            match primary_request(client, token, body) {
                Ok(v) => { reset_route(); return Ok(v) }
                Err(PrimaryError::Refused(status)) => { reset_route(); return Err(PrimaryError::Refused(status).into()) }
                Err(PrimaryError::Retryable(_) | PrimaryError::Connection | PrimaryError::Reply) => {}
            }
        }
        let (status, bytes) = relay_client::fallback(client, token, body)?;
        RU_ACTIVE.store(true, Ordering::Relaxed);
        if !relay_first {
            if let Ok(mut next) = RETRY_PRIMARY_AT.lock() {
                *next = Some(Instant::now() + Duration::from_secs(60));
            }
        }
        if !(200..300).contains(&status) { return Err(format!("HTTP {status}").into()); }
        return serde_json::from_slice(&bytes).map_err(|_| "Invalid app reply via RU fallback".into());
    }
    primary_request(client, token, body).map_err(Into::into)
}

// Allow only the selected installation and one literal sibling, not arbitrary
// history directories or targets supplied as paths by the server.
struct HistoryDirs {
    normal: Dir,
    statistics: Dir,
    statistics_path: std::path::PathBuf,
}

impl HistoryDirs {
    fn open(normal_path: &Path) -> Result<Self> {
        if discovery::canonical_normal(normal_path).as_deref() != Some(normal_path) {
            return Err("The selected Normal folder moved or changed".into());
        }
        let statistics_path = normal_path.parent().ok_or("Missing Statistics directory")?.to_owned();
        let statistics = Dir::open_ambient_dir(&statistics_path, ambient_authority())?;
        if !statistics.symlink_metadata("Normal")?.file_type().is_dir() {
            return Err("The selected Normal folder is no longer a directory".into());
        }
        let normal = statistics.open_dir("Normal")?;
        Ok(Self { normal, statistics, statistics_path })
    }

    fn ranked(&self) -> Option<Dir> {
        let expected = self.statistics_path.join("Ranked");
        if !self.statistics.symlink_metadata("Ranked").ok()?.file_type().is_dir()
            || std::fs::canonicalize(&expected).ok()? != expected {
            return None;
        }
        self.statistics.open_dir("Ranked").ok()
    }
}

fn manifest_request(match_id: Option<&str>) -> serde_json::Value {
    let mut body = serde_json::json!({"action":"manifest","historyBoards":["Normal","Ranked"]});
    if match_id.is_none() { body["v2"]=serde_json::json!(true); }
    if let Some(id) = match_id { body["matchId"] = serde_json::json!(id); }
    body
}

fn watch(dirs: &HistoryDirs, match_id: Option<&str>) -> Result<()> {
    println!("Watch mode: only current-match JSON files listed by the server in Normal and its optional Ranked sibling.");
    println!("Entire matching history is sent to {} when changed. First snapshot is a baseline.", ENDPOINT);
    println!("No unrelated files, no recursive scan. Stop with Ctrl+C. Editable JSON is not proof of identity.");
    print!("Type WATCH to start: ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if answer.trim() != "WATCH" { return Ok(()); }
    let token = rpassword::prompt_password("Paste your Octagon upload token: ")?;
    let token = token.trim();
    if !valid_token(token) { return Err("Invalid upload token".into()); }
    let stop = std::sync::atomic::AtomicBool::new(false);
    watch_loop(dirs, match_id, token, &stop, |line| println!("{line}"), |_| {}, |_| {})
}

fn normal_candidates(folder: Option<&str>) -> Vec<std::path::PathBuf> {
    match folder {
        Some(folder) => discovery::find_from(Path::new(folder)),
        None => discovery::discover(),
    }
}

fn locate(folder: Option<&str>) -> Result<()> {
    let candidates = normal_candidates(folder);
    if candidates.is_empty() {
        return Err("No Aimbeast Normal history folder found. Supply your Steam or Aimbeast folder.".into());
    }
    for path in candidates { println!("{}", path.display()); }
    Ok(())
}

fn start_watch(folder: Option<&str>, match_id: Option<&str>) -> Result<()> {
    if match_id.is_some_and(|id| !valid_match(id)) { return Err("Invalid match ID".into()); }
    let candidates = normal_candidates(folder);
    let [selected] = &candidates[..] else {
        return Err(if candidates.is_empty() {
            "No Aimbeast Normal history folder found. Select your Steam or Aimbeast folder."
        } else {
            "Multiple Aimbeast installations found. Run locate and pass the exact Normal folder to watch."
        }.into());
    };
    let dirs = HistoryDirs::open(selected)?;
    println!("Normal history folder: {}", selected.display());
    watch(&dirs, match_id)
}

// This transport seam exists for deterministic unit tests, never as a user
// setting. Production always uses request(), whose only endpoint is fixed.
trait WatchTransport {
    fn manifest(&mut self, body: &serde_json::Value) -> Result<Manifest>;
    fn observe(&mut self, body: &serde_json::Value) -> Result<Observation>;
    fn manifest_is_fresh(&self)->bool {true}
    fn ready_to_observe(&self)->bool {true}
}

// Local file scans and server manifest refreshes deliberately have separate clocks.
const FILE_POLL:Duration=Duration::from_millis(500);
// No history to watch (or the server is unavailable): avoid the active scan cadence.
const IDLE_POLL:Duration=Duration::from_secs(2);
fn history_poll(idle: bool) -> Duration { if idle { IDLE_POLL } else { FILE_POLL } }
const MANIFEST_POLL:Duration=Duration::from_secs(15);
const RATE_BACKOFF:Duration=Duration::from_secs(65);
struct HttpWatch<'a> {
    client: Client, token: &'a str,
    cached:Option<Manifest>, manifest_error:Option<String>,
    next_manifest:Instant, next_observe:Instant, fresh:bool,
}
impl WatchTransport for HttpWatch<'_> {
    fn manifest(&mut self, body: &serde_json::Value) -> Result<Manifest> {
        self.fresh=false;
        if Instant::now()<self.next_manifest {
            return self.cached.clone().ok_or_else(||self.manifest_error.clone().unwrap_or_else(||"Manifest unavailable".into()).into());
        }
        let result:Result<Manifest>=request(&self.client,self.token,body);
        match result {
            Ok(m)=>{
                self.next_manifest=Instant::now()+MANIFEST_POLL;
                self.cached=Some(m.clone());self.manifest_error=None;self.fresh=true;
                Ok(m)
            }
            Err(e)=>{
                let msg=e.to_string();
                self.next_manifest=Instant::now()+if msg.starts_with("HTTP 429"){RATE_BACKOFF}else{MANIFEST_POLL};
                self.cached=None;self.manifest_error=Some(msg);
                Err(e)
            }
        }
    }
    fn observe(&mut self, body: &serde_json::Value) -> Result<Observation> {
        let result:Result<Observation>=request(&self.client,self.token,body);
        if let Err(e)=&result{
            let msg=e.to_string();
            // Never retry a failing upload twice per second, including on a relay outage.
            // A target-specific refusal must not block another eligible fight.
            if !target_refusal(&msg) {
                self.next_observe=Instant::now()+if msg.starts_with("HTTP 429"){RATE_BACKOFF}else{Duration::from_secs(3)};
                self.cached=None;
                self.manifest_error=Some("Waiting for current authorized match data".into());
                self.next_manifest=self.next_manifest.max(self.next_observe);
            }
        }
        result
    }
    fn manifest_is_fresh(&self)->bool {self.fresh}
    fn ready_to_observe(&self)->bool {Instant::now()>=self.next_observe}
}

/// Common presentation contract for history and the optional local journal.
/// A queue count is known only after authorized sources have been sampled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SyncSignal { Queue { pending:Option<usize> }, ResultSent, ConnectionLost, ConnectionRestored }

#[derive(Clone, Hash, Eq, PartialEq, Serialize)]
enum HistoryTarget {
    Legacy { fight:String, slot:u8, revision:u32, board:String, name:String },
    V2 { scenario:String, window:String, board:String, name:String },
}
impl HistoryTarget {
    fn path(&self) -> (&str,&str) {
        match self {Self::Legacy{board,name,..}|Self::V2{board,name,..}=>(board,name)}
    }
    fn body(&self,raw:&str)->serde_json::Value {
        use serde_json::json;
        match self {
            Self::Legacy{fight,slot,revision,board,name}=>json!({"action":"observe","matchId":fight,"slot":slot,"revision":revision,"filename":name,"board":board,"raw":raw}),
            Self::V2{scenario,window,board,name}=>json!({"action":"v2Observe","windowKey":window,"scenarioId":scenario,"filename":name,"board":board,"raw":raw})
        }
    }
}
fn authorized_targets(m:&Manifest)->Result<Vec<HistoryTarget>>{
    if m.targets.len()>6 || m.v2_targets.len()>40{return Err("Unexpected manifest size".into());}
    let board_ok=|s:&str|matches!(s,"Normal"|"Ranked");
    if m.v2_mod.is_some() || !m.v2_targets.is_empty() {
        return Ok(m.v2_targets.iter().filter(|t|valid_name(&t.filename)&&board_ok(&t.board)
            && !t.scenario_id.is_empty() && t.scenario_id.len()<=20 && t.scenario_id.bytes().all(|b|b.is_ascii_digit())
            &&t.window_key.len()==64&&t.window_key.bytes().all(|c|c.is_ascii_hexdigit())).map(|t|HistoryTarget::V2{scenario:t.scenario_id.clone(),window:t.window_key.clone(),board:t.board.clone(),name:t.filename.clone()}).collect());
    }
    let Some(f)=&m.fight else{return Ok(Vec::new());};
    if !valid_match(&f.id){return Err("Invalid match from server".into());}
    Ok(m.targets.iter().filter(|t|valid_name(&t.filename)&&board_ok(&t.board)&&(1..=3).contains(&t.slot)&&t.revision>0)
        .map(|t|HistoryTarget::Legacy{fight:f.id.clone(),slot:t.slot,revision:t.revision,board:t.board.clone(),name:t.filename.clone()}).collect())
}
fn target_refusal(s:&str)->bool{s.starts_with("HTTP 409")||s.starts_with("HTTP 422")}
struct CachedFile { stamp:FileStamp, verified:Instant, normalized:std::sync::Arc<str> }
#[derive(Default)]
struct HistoryCache(std::collections::HashMap<(String,String),CachedFile>);
impl HistoryCache{
    fn read(&mut self,dir:&Dir,board:&str,name:&str)->Result<std::sync::Arc<str>> {
        let key=(board.to_string(),name.to_string());
        let stamp=stamp(&dir.symlink_metadata(name)?).ok_or("Not a supported regular history")?;
        if let Some(c)=self.0.get(&key) {
            // Coarse-mtime filesystems can rewrite at equal size; periodically
            // read again even if metadata matches. Failed reads are never cached.
            if c.stamp==stamp&&c.verified.elapsed()<Duration::from_secs(10){return Ok(c.normalized.clone());}
        }
        let file=read_raw_run(dir,name)?;
        let raw=normalized_history(&file.raw).filter(|s|s.len()<=MAX_FILE).ok_or("Unsupported or incomplete Aimbeast history")?;
        let normalized=std::sync::Arc::<str>::from(raw);
        self.0.insert(key,CachedFile{stamp,verified:Instant::now(),normalized:normalized.clone()});
        Ok(normalized)
    }
}
fn wait_for_poll(stop: &AtomicBool, delay: Duration) {
    if delay == IDLE_POLL {
        // One sleeping timer while idle. No game I/O and no repaint in this worker.
        if !stop.load(Ordering::Relaxed) { std::thread::sleep(delay); }
        return;
    }
    for _ in 0..2 {
        if stop.load(Ordering::Relaxed) { break; }
        std::thread::sleep(delay / 2);
    }
}

// Shared CLI/GUI worker. All filesystem reads are constrained to the explicit
// directory capability; the GUI can opt into a second fixed 143 endpoint.
fn watch_loop(dirs: &HistoryDirs, match_id: Option<&str>, token: &str,
              stop: &std::sync::atomic::AtomicBool, log: impl FnMut(String), update:impl FnMut(&Manifest), signal:impl FnMut(SyncSignal)) -> Result<()> {
    let client = Client::builder().https_only(true).redirect(Policy::none()).no_proxy()
        .timeout(Duration::from_secs(15)).build()?;
    let store=outbox::Store::open(token,&dirs.statistics_path,match_id)?;
    watch_with_outbox(dirs, match_id, stop, &mut HttpWatch {
        client, token, cached:None, manifest_error:None,
        next_manifest:Instant::now(),next_observe:Instant::now(),fresh:false
    }, log, update, signal, wait_for_poll,Some(store))
}

#[cfg(test)]
fn watch_with_transport(dirs: &HistoryDirs, match_id: Option<&str>, stop: &std::sync::atomic::AtomicBool,
                        transport: &mut impl WatchTransport, log: impl FnMut(String),
                        update: impl FnMut(&Manifest), signal: impl FnMut(SyncSignal),
                        mut wait: impl FnMut(&std::sync::atomic::AtomicBool)) -> Result<()> {
    watch_with_outbox(dirs,match_id,stop,transport,log,update,signal,|stop,_|wait(stop),None)
}
fn watch_with_outbox(dirs: &HistoryDirs, match_id: Option<&str>, stop: &std::sync::atomic::AtomicBool,
                        transport: &mut impl WatchTransport, mut log: impl FnMut(String),
                        mut update: impl FnMut(&Manifest), mut signal: impl FnMut(SyncSignal),
                        mut wait: impl FnMut(&std::sync::atomic::AtomicBool, Duration), store:Option<outbox::Store>) -> Result<()> {
    use std::collections::{HashMap,HashSet};
    use std::sync::Arc;
    if let Some(s)=&store {
        let n=s.sweep()?;
        if n>0{log(format!("{n} local review file(s) expired or exceeded retention."));}
    }
    let mut first=HashMap::<HistoryTarget,Arc<str>>::new();
    // A damaged snapshot must never be replaced with a new baseline. Pause only its
    // own target until recovery/restart; healthy boards and other matches can proceed.
    let mut blocked=HashSet::<HistoryTarget>::new();
    let mut old_targets=None;
    let mut last=HashMap::<HistoryTarget,Arc<str>>::new();
    let mut rejected=HashMap::<HistoryTarget,(Arc<str>,Instant)>::new();
    let mut review_seen=HashMap::<HistoryTarget,Arc<str>>::new();
    let mut review_error=HashSet::<HistoryTarget>::new();
    let mut cache=HistoryCache::default();
    let mut waiting=HashSet::new();
    let mut manifest_error=None;
    let mut prev_queue:Option<Option<usize>>=None;
    let mut broken=false;
    let mut cursor=0usize;
    while !stop.load(Ordering::Relaxed) {
        let m=match transport.manifest(&manifest_request(match_id)) {
            Ok(m)=>m,Err(e)=>{
                let msg=e.to_string();
                if msg.starts_with("HTTP 401"){return Err("Token expired or revoked".into());}
                if manifest_error.as_ref()!=Some(&msg){log(format!("Manifest unavailable: {msg}"));manifest_error=Some(msg);}
                if !broken{signal(SyncSignal::ConnectionLost);broken=true;}
                if prev_queue!=Some(None){signal(SyncSignal::Queue{pending:None});prev_queue=Some(None);}
                wait(stop,history_poll(true));continue;
            }
        };
        let fresh=transport.manifest_is_fresh();
        if fresh{update(&m);}
        if manifest_error.take().is_some(){log("Manifest connection recovered.".into());}
        let targets=authorized_targets(&m)?;
        if old_targets.as_ref()!=Some(&targets) {
            first.retain(|t,_|targets.contains(t));
            if let Some(store)=&store {
                let (saved,held,expired)=store.retain(&targets)?;
                if saved>0 {log(format!("{saved} unavailable target snapshot(s) saved for local review; not uploaded."));}
                if held>0 {log(format!("{held} retired recovery file(s) need manual inspection; left untouched."));}
                if expired>0 {log(format!("{expired} local review file(s) expired or exceeded retention."));}
                blocked.retain(|t|targets.contains(t));
                for t in &targets {
                    if !first.contains_key(t) {
                        match store.load(t){
                            Ok(Some(raw))=>{blocked.remove(t);first.insert(t.clone(),raw.into());},
                            Ok(None)=>{blocked.remove(t);},
                            Err(_)=>{if blocked.insert(t.clone()){let(b,n)=t.path();log(format!("{b}/{n}: damaged or unreadable recovery snapshot; this target is paused. Restore the file and restart; other targets continue."));}}
                        }
                    }
                }
            }
            old_targets=Some(targets.clone());
        }
        last.retain(|t,_|targets.contains(t));
        waiting.retain(|t|targets.contains(t));
        rejected.retain(|t,_|targets.contains(t));
        review_seen.retain(|t,_|first.contains_key(t));
        review_error.retain(|t|first.contains_key(t));
        cache.0.retain(|(b,n),_|targets.iter().any(|t|t.path()==(b.as_str(),n.as_str())));
        let ranked=targets.iter().any(|t|t.path().0=="Ranked").then(||dirs.ranked()).flatten();
        let mut queue=Vec::new();
        for target in &targets{
            if blocked.contains(target){continue;}
            let (board,name)=target.path();
            // Always finish the oldest unacknowledged observation before
            // sampling its cumulative successor. A lost baseline receipt
            // must never silently turn a later scored run into a baseline.
            let dir=if board=="Normal"{Some(&dirs.normal)}else{ranked.as_ref()};
            if let Some(raw)=first.get(target){
                // The first snapshot remains the ONLY automatic request. During
                // a current manifest-authorized poll the source can advance and then
                // be truncated by the game. Preserve validated intermediate bytes
                // locally; do not infer a play time or submit them under a new window.
                if let (Some(store),Some(d))=(&store,dir){
                    if let Ok(candidate)=cache.read(d,board,name){
                        if &candidate!=raw && review_seen.get(target)!=Some(&candidate){
                            match store.copy_for_review(target,&candidate,"intermediate"){
                                Ok(expired)=>{
                                    review_seen.insert(target.clone(),candidate);review_error.remove(target);
                                    log(format!("{board}/{name}: changed history saved for local review while an earlier snapshot awaits its receipt; not counted by this copy."));
                                    if expired>0{log(format!("{expired} local review file(s) exceeded retention."));}
                                },
                                Err(_)=>{if review_error.insert(target.clone()){log(format!("{board}/{name}: could not save intermediate history for local review; preserve the game file."));}}
                            }
                        }
                    }
                }
                queue.push((target.clone(),raw.clone()));continue;
            }
            let raw=dir.ok_or_else(||->Box<dyn Error>{"Ranked history folder not present".into()}).and_then(|d|cache.read(d,board,name));
            let raw=match raw {Ok(v)=>v,Err(_)=>{
                if waiting.insert(target.clone()){log(format!("Waiting for readable Aimbeast history: {board}/{name}"));}
                continue;
            }};
            waiting.remove(target);
            if last.get(target)!=Some(&raw){
                if rejected.get(target).is_some_and(|(p,at)|p==&raw&&at.elapsed()<Duration::from_secs(60)){continue;}
                if let Some(store)=&store{store.save(target,&raw)?;}
                first.insert(target.clone(),raw.clone());
                queue.push((target.clone(),raw));
            }
        }
        let mut pending=queue.len();
        let count_known=blocked.is_empty().then_some(pending);
        if prev_queue!=Some(count_known){signal(SyncSignal::Queue{pending:count_known});prev_queue=Some(count_known);}
        let mut network_err=false;
        let count=targets.len();
        if count>0&&cursor!=0 {
            // Advance by the original target list, not by the shrinking
            // queue length, so a consistently failing target cannot starve peers.
            queue.sort_by_key(|(t,_)|(targets.iter().position(|x|x==t).unwrap()+count-(cursor%count))%count);
        }
        for (target,raw) in queue {
            if stop.load(Ordering::Relaxed)||!transport.ready_to_observe(){break;}
            if rejected.get(&target).is_some_and(|(p,at)|p==&raw&&at.elapsed()<Duration::from_secs(60)){continue;}
            let (board,name)=target.path();
            let response=transport.observe(&target.body(&raw)).and_then(|r|{
                if matches!(r.state.as_str(),"BASELINE"|"UNCHANGED"|"COUNTED"|"OBSERVED"|"AMBIGUOUS"){Ok(r)}
                else{Err("Unrecognized history receipt; original snapshot retained".into())}
            });
            match response{
                Ok(o)=>{
                    if broken{signal(SyncSignal::ConnectionRestored);broken=false;}
                    if o.new_runs>0&&matches!(o.state.as_str(),"COUNTED"|"OBSERVED"){signal(SyncSignal::ResultSent);}
                    log(format!("{board}/{name}: {} · {} new runs · score {}",o.state,o.new_runs,o.score.as_deref().unwrap_or("—")));
                    if let Some(store)=&store{
                        if o.needs_review(){
                            let expired=store.review(&target,&raw,"ambiguous")?;
                            log(format!("{board}/{name}: one or more rows or match windows need local review; see the server-confirmed score above."));
                            if expired>0{log(format!("{expired} local review file(s) exceeded retention."));}
                        }else{store.ack(&target)?;}
                    }
                    first.remove(&target);rejected.remove(&target);last.insert(target,raw);pending-=1;
                }
                Err(e)=>{
                    let msg=e.to_string();
                    if msg.starts_with("HTTP 401"){return Err("Token expired or revoked".into());}
                    cursor=(targets.iter().position(|t|t==&target).unwrap()+1)%count;
                    if target_refusal(&msg){
                        log(format!("{board}/{name}: {msg}. Check match eligibility or submit for review."));
                        // 409 may be retryable (including an older server's "Retry snapshot").
                        // Do not replace the original with a later cumulative unobserved file.
                        let hold=msg.starts_with("HTTP 409");
                        if let Some(store)=&store{
                            let expired=if hold {store.copy_for_review(&target,&raw,"refused")?}
                                else {store.review(&target,&raw,"refused")?};
                            log(format!("{board}/{name}: refused snapshot preserved for local review."));
                            if expired>0{log(format!("{expired} local review file(s) exceeded retention."));}
                        }
                        if !hold{first.remove(&target);pending-=1;}
                        rejected.insert(target,(raw,Instant::now()));
                    }else{
                        if !broken {log(format!("{board}/{name}: {msg}; will retry."));signal(SyncSignal::ConnectionLost);broken=true;}
                        network_err=true;break;
                    }
                }
            }
        }
        if broken&&!network_err&&pending==0&&fresh{signal(SyncSignal::ConnectionRestored);broken=false;}
        let count_known=blocked.is_empty().then_some(pending);
        if prev_queue!=Some(count_known){signal(SyncSignal::Queue{pending:count_known});prev_queue=Some(count_known);}
        wait(stop,history_poll(count==0||network_err));
    }
    Ok(())
}

fn usage() {
    eprintln!("143 Octagon Sync\n  octagon-sync locate [Steam/Aimbeast/Normal folder]\n  octagon-sync watch [Steam/Aimbeast/Normal folder] [match-id]\n\nAdvanced manual mode:\n  octagon-sync list <folder>\n  octagon-sync submit <folder> <match-id> <file.json> [file.json ...]");
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, folder] if cmd == "list" => {
            let dir = Dir::open_ambient_dir(folder, ambient_authority())?;
            list(&dir)
        }
        [cmd] if cmd == "locate" => locate(None),
        [cmd, folder] if cmd == "locate" => locate(Some(folder)),
        [cmd] if cmd == "watch" => start_watch(None, None),
        [cmd, folder] if cmd == "watch" => start_watch(Some(folder), None),
        [cmd, folder, match_id] if cmd == "watch" => start_watch(Some(folder), Some(match_id)),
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

#[cfg(feature="gui")]
mod updater;
#[cfg(feature="gui")]
mod gui;

#[cfg(any(feature="gui", test))]
fn gui_launch_mode(args: &[std::ffi::OsString]) -> Option<bool> {
    match args {
        [] => Some(false),
        [flag] if flag == "--background" => Some(true),
        _ => None,
    }
}

fn main() {
    #[cfg(feature="gui")]
    if let Some(background) = gui_launch_mode(&env::args_os().skip(1).collect::<Vec<_>>()) {
        #[cfg(windows)]
        if !background { startup::migrate_legacy(); }
        if let Err(e) = gui::launch(background) { eprintln!("GUI: {e}"); std::process::exit(1); }
        return;
    }
    if let Err(e) = run() { eprintln!("Error: {e}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_switch_never_intercepts_cli_commands() {
        assert_eq!(gui_launch_mode(&[]),Some(false));
        assert_eq!(gui_launch_mode(&["--background".into()]),Some(true));
        assert_eq!(gui_launch_mode(&["locate".into()]),None);
        assert_eq!(gui_launch_mode(&["--background".into(),"x".into()]),None);
    }
    #[test]
    fn watcher_slows_only_when_idle() {
        assert_eq!(history_poll(false),Duration::from_millis(500));
        assert_eq!(history_poll(true),Duration::from_secs(2));
    }
    #[test]
    fn empty_manifest_uses_idle_cadence_without_uploads() {
        struct Empty;
        impl WatchTransport for Empty {
            fn manifest(&mut self,_:&serde_json::Value)->Result<Manifest>{
                Ok(serde_json::from_value(serde_json::json!({"profile":{"nickname":"fixture","elo":null,
                    "division":null,"status":"ACTIVE"},"match":null,"targets":[]}))?)
            }
            fn observe(&mut self,_:&serde_json::Value)->Result<Observation>{panic!("empty manifest must not upload")}
        }
        let tmp=tempfile::tempdir().unwrap();
        let path=tmp.path().join("Aimbeast/Trainer/Statistics/Normal");
        std::fs::create_dir_all(&path).unwrap();
        let canonical=discovery::canonical_normal(&path).expect("fixture Normal directory");
        let dirs=HistoryDirs::open(&canonical).unwrap();
        let stop=AtomicBool::new(false);
        let mut periods=vec![];
        watch_with_outbox(&dirs,None,&stop,&mut Empty,|_|{},|_|{},|_|{},|flag,period|{
            periods.push(period);
            if periods.len()==4 {flag.store(true,Ordering::Relaxed);}
        },None).unwrap();
        assert_eq!(periods,vec![IDLE_POLL;4]);
    }
    #[test]
    fn manifest_accepts_null_category() {
        let manifest:Manifest=serde_json::from_value(serde_json::json!({
            "profile":{"nickname":"QA","elo":1300,"division":"orange","status":"ACTIVE","avatarKey":null},
            "match":{"id":"qa","week":1,"state":"DRAFTING","cutoff":"2099-01-01","opponents":[],
                "scenarios":[{"slot":1,"name":"PASU","category":null,"score":null,"baseline":false},
                {"slot":2,"name":"TRACK","category":"tracking","score":"123","baseline":true}]},
            "targets":[]
        })).unwrap();
        let scenarios=manifest.fight.unwrap().scenarios;
        assert_eq!(scenarios[0].category,None);
        assert_eq!(scenarios[1].category.as_deref(),Some("tracking"));
    }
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
    fn automatic_history_validation() {
        let sample = serde_json::json!({"Date":["3/12/2026"],"Score":[883],"ExtraScore":[0],"Accuracy":[75],
            "CriticalRate":[0],"Damage":[510],"Kills":[102],"TTK":[0],"TBK":[1.165924],"DistanceTraveled":[0]});
        assert!(normalized_history(&sample.to_string()).is_some());
        let mut bad=sample.clone();
        bad["Secret"]=serde_json::json!("not allowed");
        assert!(normalized_history(&bad.to_string()).is_none());
        bad=sample.clone();bad["Score"]=serde_json::json!([883,854]);
        assert!(normalized_history(&bad.to_string()).is_none());
        bad=sample.clone();bad["Date"]=serde_json::json!(["token"]);
        assert!(normalized_history(&bad.to_string()).is_none());
        assert!(normalized_history(r#"{"password":"private"}"#).is_none());
        let duplicate=format!("{{\"Date\":\"private text\",{}", &sample.to_string()[1..]);
        assert!(!normalized_history(&duplicate).unwrap().contains("private text"));
    }
    #[test]
    fn utf16_history() {
        let raw = "{\"Date\":[],\"Score\":[]}";
        let bytes: Vec<u8> = [0xff,0xfe].into_iter().chain(raw.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode_history(bytes).unwrap(),raw);
        assert!(decode_history(vec![0xff,0xfe,0x7b]).is_err());
    }
    #[test]
    fn in_memory_watch_transport_keeps_normal_and_ranked_separate() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::{fs, path::PathBuf};
        use serde_json::{json, Value};

        fn sample(scores: &[u64]) -> String {
            let n=scores.len();
            json!({"Date":vec!["3/12/2026";n],"Score":scores,"ExtraScore":vec![0;n],
                "Accuracy":vec![75;n],"CriticalRate":vec![0;n],"Damage":vec![0;n],
                "Kills":vec![0;n],"TTK":vec![0;n],"TBK":vec![0;n],"DistanceTraveled":vec![0;n]}).to_string()
        }

        #[derive(Default)]
        struct Mock { manifest_calls: usize, snapshots: Vec<(String,Vec<u64>)> }
        impl WatchTransport for Mock {
            fn manifest(&mut self, body: &Value) -> Result<Manifest> {
                assert_eq!(*body,json!({"action":"manifest","matchId":"qa-match","historyBoards":["Normal","Ranked"]}));
                self.manifest_calls+=1;
                Ok(serde_json::from_value(json!({
                    "profile":{"nickname":"QA","elo":null,"division":null,"status":"ACTIVE","avatarKey":null},
                    "match":{"id":"qa-match","week":1,"state":"LIVE","cutoff":"2099-01-01","opponents":[],"scenarios":[]},
                    "targets":[{"slot":1,"revision":1,"filename":"normal.json","board":"Normal"},
                               {"slot":1,"revision":1,"filename":"normal.json","board":"Ranked"}]
                }))?)
            }
            fn observe(&mut self, body: &Value) -> Result<Observation> {
                assert_eq!(body["action"], "observe");
                assert_eq!(body["matchId"], "qa-match");
                assert_eq!(body["slot"], 1);
                assert_eq!(body["revision"], 1);
                assert_eq!(body["filename"], "normal.json");
                let sent:Value=serde_json::from_str(body["raw"].as_str().unwrap())?;
                let scores:Vec<u64>=serde_json::from_value(sent["Score"].clone())?;
                self.snapshots.push((body["board"].as_str().unwrap().to_owned(), scores));
                let baseline=self.snapshots.len()==1;
                Ok(Observation{state:(if baseline {"BASELINE"} else {"OBSERVED"}).into(),
                    new_runs:if baseline {0}else{1},score:(!baseline).then_some("900".into()),review:Default::default()})
            }
        }

        struct Cleanup(PathBuf);
        impl Drop for Cleanup { fn drop(&mut self){let _=fs::remove_dir_all(&self.0);} }
        let root=env::temp_dir().join(format!("octagon-watch-transport-{}",std::process::id()));
        fs::create_dir(&root).unwrap();
        let _cleanup=Cleanup(root.clone());
        let normal=root.join("Trainer/Statistics/Normal");
        fs::create_dir_all(&normal).unwrap();
        fs::write(normal.join("normal.json"),sample(&[950])).unwrap();
        fs::write(normal.join("ranked.json"),sample(&[9999])).unwrap();
        fs::write(normal.join("unlisted.json"),sample(&[7777])).unwrap();
        let ranked=normal.parent().unwrap().join("Ranked");
        let dirs=HistoryDirs::open(&fs::canonicalize(&normal).unwrap()).unwrap();
        assert!(dirs.ranked().is_none());
        #[cfg(unix)]
        {
            let unrelated=root.join("unrelated");
            fs::create_dir(&unrelated).unwrap();
            std::os::unix::fs::symlink(&unrelated, &ranked).unwrap();
            assert!(dirs.ranked().is_none());
            fs::remove_file(&ranked).unwrap();
        }
        let mut mock=Mock::default();
        let mut log=Vec::new();
        let mut n=0;
        let stop=AtomicBool::new(false);
        watch_with_transport(&dirs,Some("qa-match"),&stop,&mut mock,|s| log.push(s),|_|{},|_|{},
            |control|{
                n+=1;
                if n==1 {
                    fs::write(normal.join("normal.json"),sample(&[950,900])).unwrap();
                    fs::create_dir(&ranked).unwrap();
                    fs::write(ranked.join("normal.json"),sample(&[950,900])).unwrap();
                    fs::write(ranked.join("unlisted.json"),sample(&[8888])).unwrap();
                }
                if n==3 { control.store(true,Ordering::Relaxed); }
            }).unwrap();
        assert_eq!(mock.manifest_calls,3);
        assert_eq!(mock.snapshots,vec![(String::from("Normal"),vec![950]),(String::from("Normal"),vec![950,900]),(String::from("Ranked"),vec![950,900])]);
        assert!(log.iter().any(|s|s.contains("BASELINE")&&s.contains("0 new runs")));
        assert!(log.iter().any(|s|s.contains("OBSERVED")&&s.contains("1 new runs")&&s.contains("900")));
    }
    #[test]
    fn identity_validation() {
        assert!(valid_match("0123-abcd"));
        assert!(!valid_match("../id"));
        assert!(valid_token(&"ab".repeat(32)));
        assert!(!valid_token(&"AB".repeat(32)));
    }
}

#[test]
fn v2_display_manifest_is_backward_compatible(){
    let old=serde_json::json!({"profile":{"nickname":"QA","elo":null,"division":null,"status":"ACTIVE","avatarKey":null},"match":null,"targets":[]});
    let m:Manifest=serde_json::from_value(old.clone()).unwrap();
    assert!(m.v2_fights.is_none());
    let mut next=old;
    next["v2Fights"]=serde_json::json!([
        {"id":"a","mode":"BLITZ_3","state":"ACTIVE","opponent":"Player A","cutoff":"2026-12-14T12:00:00Z","finalizeAt":"2026-12-14T12:30:00Z","scenarios":[{"slot":1,"name":"Target Galaxy","playMode":"normal","score":"1450","opponentScore":"1390","cutoff":"2026-12-14T12:00:00Z"}]},
        {"id":"b","mode":"RAPID","state":"FINALIZING","opponent":"Player B","cutoff":"2026-12-14T10:00:00Z","finalizeAt":"2026-12-14T11:00:00Z","scenarios":[{"slot":1,"name":"Clover","playMode":"ranked","score":null,"opponentScore":"1000","cutoff":"2026-12-14T10:00:00Z"}]}
    ]);
    let m:Manifest=serde_json::from_value(next).unwrap();
    assert!(m.fight.is_none());
    let fights=m.v2_fights.unwrap();
    assert_eq!(fights.len(),2);
    assert_eq!(fights[0].scenarios[0].score.as_deref(),Some("1450"));
    assert_eq!(fights[1].state,"FINALIZING");
}
#[test] fn retry_only_network_errors(){
 for code in [403,408,502,503] {assert!(can_retry(code));}
 for code in [401,409,422,429,302] {assert!(!can_retry(code));}
}
