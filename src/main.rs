//! User-authorized run synchronization. GUI features are opt-in.
#![cfg_attr(all(windows, feature="gui"), windows_subsystem="windows")]
mod discovery;
#[cfg(all(windows,feature="gui"))]
mod startup;
#[cfg(feature="gui")]
mod offline;
use std::sync::atomic::{AtomicBool,Ordering};
const RELAY:&str="https://sync.143aim.club/api/octagon/desktop";
static USE_RELAY:AtomicBool=AtomicBool::new(false);
static PRIMARY_FIRST:AtomicBool=AtomicBool::new(false);
fn can_retry(code:u16)->bool{matches!(code,403|408|500..=599)}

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
    let raw = decode_history(data)?;
    if raw.len() > MAX_FILE { return Err("Decoded file too large".into()); }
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
struct Observation { state: String, new_runs: u32, score: Option<String> }

fn request<T: serde::de::DeserializeOwned>(
    client: &Client, token: &str, body: &serde_json::Value
) -> Result<T> {
    let relay = USE_RELAY.load(Ordering::Relaxed);
    let mut urls = [ENDPOINT, RELAY];
    if relay && !PRIMARY_FIRST.load(Ordering::Relaxed) { urls.swap(0,1); }
    for (i,url) in urls.into_iter().enumerate() {
        let retry=relay && i==0;
        let response=client.post(url).bearer_auth(token).json(body).send();
        let r=match response {
            Ok(r)=>r, Err(_) if retry=>continue, Err(_)=>return Err("Connection failed".into())
        };
        let status=r.status();
        if retry && can_retry(status.as_u16()){continue}
        if !status.is_success(){return Err(format!("HTTP {status}").into());}
        let mut bytes=Vec::new();
        if r.take(131073).read_to_end(&mut bytes).is_err() || bytes.len()>131072{
            if retry {continue}
            return Err("Incomplete or oversized server reply".into())
        }
        match serde_json::from_slice(&bytes){
            Ok(value)=>{
                if relay {PRIMARY_FIRST.store(url==ENDPOINT,Ordering::Relaxed);}
                return Ok(value)
            }
            Err(_) if retry=>continue,
            Err(_)=>return Err("Invalid server reply".into())
        }
    }
    Err("Connection failed".into())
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
    watch_loop(dirs, match_id, token, &stop, |line| println!("{line}"), |_| {})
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
            self.next_observe=Instant::now()+if msg.starts_with("HTTP 429"){RATE_BACKOFF}else{Duration::from_secs(3)};
        }
        result
    }
    fn manifest_is_fresh(&self)->bool {self.fresh}
    fn ready_to_observe(&self)->bool {Instant::now()>=self.next_observe}
}

fn cached_history(cache:&mut std::collections::HashMap<(String,String),(String,String)>,board:&str,name:&str,raw:&str)->Option<String>{
    let key=(board.to_owned(),name.to_owned());
    if let Some((original,normalized))=cache.get(&key){
        if original==raw{return Some(normalized.clone());}
    }
    let normalized=normalized_history(raw)?;
    cache.insert(key,(raw.to_owned(),normalized.clone()));
    Some(normalized)
}
fn wait_for_poll(stop: &std::sync::atomic::AtomicBool) {
    use std::sync::atomic::Ordering;
    for _ in 0..2 {
        if stop.load(Ordering::Relaxed) { break; }
        std::thread::sleep(FILE_POLL/2);
    }
}

// Shared CLI/GUI worker. All filesystem reads are constrained to the explicit
// directory capability; the GUI can opt into a second fixed 143 endpoint.
fn watch_loop(dirs: &HistoryDirs, match_id: Option<&str>, token: &str,
              stop: &std::sync::atomic::AtomicBool, log: impl FnMut(String), update:impl FnMut(&Manifest)) -> Result<()> {
    let client = Client::builder().https_only(true).redirect(Policy::none()).no_proxy()
        .timeout(Duration::from_secs(15)).build()?;
    watch_with_transport(dirs, match_id, stop, &mut HttpWatch {
        client, token, cached:None, manifest_error:None,
        next_manifest:Instant::now(),next_observe:Instant::now(),fresh:false
    }, log, update, wait_for_poll)
}

fn watch_with_transport(dirs: &HistoryDirs, match_id: Option<&str>, stop: &std::sync::atomic::AtomicBool,
                        transport: &mut impl WatchTransport, mut log: impl FnMut(String),
                        mut update: impl FnMut(&Manifest),
                        mut wait: impl FnMut(&std::sync::atomic::AtomicBool)) -> Result<()> {
    use std::sync::atomic::Ordering;
    let mut last: std::collections::HashMap<(u8,u32,String,String), String> = Default::default();
    let mut waiting = std::collections::HashSet::new();
    let mut current_match:Option<String>=None;
    let mut last_v2=std::collections::HashMap::<(String,String,String),(String,String)>::new();
    let mut waiting_v2=std::collections::HashSet::<(String,String,String)>::new();
    let mut parsed=std::collections::HashMap::<(String,String),(String,String)>::new();
    let mut manifest_error:Option<String>=None;
    while !stop.load(Ordering::Relaxed) {
        let body=manifest_request(match_id);
        match transport.manifest(&body) {
            Ok(manifest) => {
                if manifest_error.take().is_some(){log("Manifest connection recovered.".into());}
                if manifest.targets.len() > 6 { return Err("Unexpected manifest size".into()); }
                if transport.manifest_is_fresh(){update(&manifest);}
                if !transport.ready_to_observe(){wait(stop);continue;}
                if manifest.v2_targets.len()>40 {return Err("Unexpected V2 manifest size".into());}
                parsed.retain(|(board,name),_|manifest.targets.iter().any(|t|&t.board==board&&&t.filename==name)||manifest.v2_targets.iter().any(|t|&t.board==board&&&t.filename==name));
                let v2_enabled=manifest.v2_mod.is_some();
                if v2_enabled {
                    last_v2.retain(|(id,board,name),_|manifest.v2_targets.iter().any(|t|&t.scenario_id==id&&&t.board==board&&&t.filename==name));
                    waiting_v2.retain(|(id,board,name)|manifest.v2_targets.iter().any(|t|&t.scenario_id==id&&&t.board==board&&&t.filename==name));
                    let ranked=manifest.v2_targets.iter().any(|t|t.board=="Ranked").then(||dirs.ranked()).flatten();
                    for t in &manifest.v2_targets {
                        if stop.load(Ordering::Relaxed)||!transport.ready_to_observe(){break;}
                        if !valid_name(&t.filename)||t.scenario_id.is_empty()||t.scenario_id.len()>20||!t.scenario_id.bytes().all(|b|b.is_ascii_digit())||t.window_key.len()!=64{continue;}
                        let dir=match t.board.as_str(){"Normal"=>&dirs.normal,"Ranked"=>{let Some(dir)=&ranked else{continue;};dir},_=>continue};
                        let key=(t.scenario_id.clone(),t.board.clone(),t.filename.clone());
                        let file=match read_run(dir,&t.filename){Ok(f)=>f,Err(_)=>{if waiting_v2.insert(key){log(format!("Waiting for V2 history: {}",t.filename));}continue;}};
                        let Some(raw)=cached_history(&mut parsed,&t.board,&file.filename,&file.raw) else{continue;};
                        waiting_v2.remove(&key);
                        if last_v2.get(&key).is_some_and(|(prev,window)|prev==&raw&&window==&t.window_key){continue;}
                        if raw.len()>MAX_FILE{continue;}
                        let body=serde_json::json!({"action":"v2Observe","scenarioId":t.scenario_id,"filename":file.filename,"raw":raw,"board":t.board});
                        match transport.observe(&body){
                            Ok(o)=>{log(format!("V2 {}: {} · {} new runs · score {}",t.filename,o.state,o.new_runs,o.score.as_deref().unwrap_or("—")));last_v2.insert(key,(raw,t.window_key.clone()));}
                            Err(e)=>{if e.to_string().starts_with("HTTP 401"){return Err("Token expired or revoked".into());}log(format!("V2 {}: {e}",t.filename));}
                        }
                    }
                    wait(stop);continue;
                }
                let new_id=manifest.fight.as_ref().map(|m|m.id.clone());
                if current_match!=new_id {last.clear();waiting.clear();current_match=new_id.clone();log(match &new_id {Some(_)=>"Current fight updated".into(),None=>"No active fight; idle".into()});}
                let Some(active_id)=new_id else {wait(stop);continue;};
                if !valid_match(&active_id) {return Err("Invalid match from server".into());}
                last.retain(|(slot,rev,name,board),_| manifest.targets.iter().any(|t|t.slot==*slot&&t.revision==*rev&&t.filename==*name&&t.board==*board));
                waiting.retain(|(slot,rev,name,board)| manifest.targets.iter().any(|t|t.slot==*slot&&t.revision==*rev&&t.filename==*name&&t.board==*board));
                let ranked = manifest.targets.iter().any(|t| t.board == "Ranked")
                    .then(|| dirs.ranked()).flatten();
                for t in manifest.targets {
                    if stop.load(Ordering::Relaxed)||!transport.ready_to_observe() { break; }
                    if !valid_name(&t.filename) || !(1..=3).contains(&t.slot) || t.revision == 0 { continue; }
                    let dir = match t.board.as_str() {
                        "Normal" => &dirs.normal,
                        "Ranked" => { let Some(dir) = &ranked else { continue; }; dir },
                        _ => continue,
                    };
                    let key = (t.slot,t.revision,t.filename.clone(),t.board.clone());
                    let file = match read_run(dir, &t.filename) {
                        Ok(f) => f,
                        Err(_) => { if waiting.insert(key) { log(format!("Waiting for readable history: {}", t.filename)); } continue; }
                    };
                    let Some(raw) = cached_history(&mut parsed,&t.board,&file.filename,&file.raw) else {
                        if waiting.insert(key) { log(format!("Rejected non-Aimbeast history: {}", t.filename)); }
                        continue;
                    };
                    waiting.remove(&key);
                    if last.get(&key) == Some(&raw) { continue; }
                    if stop.load(Ordering::Relaxed) { break; }
                    if raw.len()>MAX_FILE {continue;}
                    log(format!("Uploading {}/{} ({} bytes)", t.board, t.filename, raw.len()));
                    let result = transport.observe(&serde_json::json!({
                        "action":"observe","matchId":active_id,"slot":t.slot,"revision":t.revision,
                        "filename":file.filename,"raw":raw,"board":t.board
                    }));
                    match result {
                        Ok(o) => {
                            log(format!("{}: {} · {} new runs · score {}",t.filename,o.state,o.new_runs,o.score.as_deref().unwrap_or("—")));
                            last.insert(key,raw);
                        }
                        Err(e) => {
                            if e.to_string().starts_with("HTTP 401") { return Err("Token expired or revoked".into()); }
                            log(format!("{}: {e}",t.filename));
                        }
                    }
                }
            }
            Err(e) => {
                if e.to_string().starts_with("HTTP 401") { return Err("Token expired or revoked".into()); }
                let message=format!("Manifest unavailable: {e}");
                if manifest_error.as_deref()!=Some(message.as_str()){log(message.clone());manifest_error=Some(message);}
            }
        }
        wait(stop);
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

fn main() {
    #[cfg(feature="gui")]
    if env::args_os().len() == 1 {
        if let Err(e) = gui::launch() { eprintln!("GUI: {e}"); std::process::exit(1); }
        return;
    }
    if let Err(e) = run() { eprintln!("Error: {e}"); std::process::exit(1); }
}

#[cfg(test)]
mod tests {
    use super::*;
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
                    new_runs:if baseline {0}else{1},score:(!baseline).then_some("900".into())})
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
        watch_with_transport(&dirs,Some("qa-match"),&stop,&mut mock,|s| log.push(s),|_|{},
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
