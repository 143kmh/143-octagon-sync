//! Persistent first-unacknowledged history for each *currently authorized*
//! board, scenario and match window. No timestamps or tokens are transmitted
//! with observations. The server alone decides eligibility and handles replay.
use super::{normalized_history, HistoryTarget, Result, MAX_FILE};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet, env, fs, io::{Read, Write}, path::{Path, PathBuf},
};
pub(super) struct Store(PathBuf, #[allow(dead_code)] fs::File);

fn digest(parts:&[&[u8]])->String {
    let mut h=Sha256::new();
    for part in parts { h.update((part.len() as u64).to_le_bytes()); h.update(part); }
    format!("{:x}",h.finalize())
}
fn key(t:&HistoryTarget)->Result<String>{
    Ok(format!("{}.pending",digest(&[&serde_json::to_vec(t)?])))
}
impl Store {
    pub(super) fn open(token:&str, source:&Path, match_id:Option<&str>)->Result<Self>{
        #[cfg(windows)] let base=env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))] let base=env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p|p.is_absolute())
            .or_else(||env::var_os("HOME").map(|h|PathBuf::from(h).join(".local/state")));
        let base=base.filter(|p|p.is_absolute()).ok_or("Cannot locate the current user's application data directory")?;
        Self::at(&base.join("143-octagon-sync/history-queue"),token,source,match_id)
    }
    pub(super) fn at(base:&Path,token:&str,source:&Path,match_id:Option<&str>)->Result<Self>{
        // No bearer token, nickname, Steam ID or absolute game path in filenames.
        let dir=base.join(digest(&[b"history/v1",token.as_bytes(),source.as_os_str().as_encoded_bytes(),match_id.unwrap_or_default().as_bytes()]));
        let mut b=fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)] {use std::os::unix::fs::DirBuilderExt;b.mode(0o700);}
        b.create(&dir)?;
        if !fs::symlink_metadata(&dir)?.is_dir(){return Err("Invalid local queue directory".into());}
        // A second GUI / CLI process must never race an in-flight checkpoint.
        // File locks are released on drain, cancel and abnormal process exit.
        let lock=fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join(".writer.lock"))?;
        lock.try_lock().map_err(|_|"This history sync is already running or its queue cannot be locked; close the other instance and retry")?;
        Ok(Self(dir,lock))
    }
    pub(super) fn save(&self,t:&HistoryTarget,raw:&str)->Result<()> {
        let mut file=tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(raw.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(self.0.join(key(t)?))?;
        Ok(())
    }
    pub(super) fn load(&self,t:&HistoryTarget)->Result<Option<String>>{
        let path=self.0.join(key(t)?);
        let m=match fs::symlink_metadata(&path){
            Ok(v)=>v,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),Err(e)=>return Err(e.into())
        };
        if !m.is_file()||m.len()>MAX_FILE as u64{return Err("Invalid recovery file; the original game history was not changed".into());}
        let mut buf=String::new();
        fs::File::open(path)?.take((MAX_FILE+1)as u64).read_to_string(&mut buf)?;
        let val=normalized_history(&buf).filter(|s|buf.len()<=MAX_FILE && s.len()<=MAX_FILE)
            .ok_or("Unreadable recovery file; the original game history was not changed")?;
        Ok(Some(val))
    }
    pub(super) fn ack(&self,t:&HistoryTarget)->Result<()> {
        match fs::remove_file(self.0.join(key(t)?)){
            Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(e)=>Err(e.into())
        }
    }
    pub(super) fn retain(&self,targets:&[HistoryTarget])->Result<()> {
        let names=targets.iter().map(key).collect::<Result<HashSet<_>>>()?;
        for e in fs::read_dir(&self.0)? {
            let e=e?;let n=e.file_name();let Some(n)=n.to_str()else{continue};
            if n.strip_suffix(".pending").is_some_and(|s|s.len()==64&&s.bytes().all(|c|c.is_ascii_hexdigit()))&&!names.contains(n) {
                fs::remove_file(e.path())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{watch_with_outbox,AtomicBool,HistoryDirs,Manifest,Observation,Ordering,WatchTransport};
    use serde_json::{json,Value};

    fn snapshot(scores:&[u32])->String{
        let n=scores.len();
        json!({"Date":vec!["12/19/2026";n],"Score":scores,"ExtraScore":vec![0;n],
            "Accuracy":vec![80;n],"CriticalRate":vec![0;n],"Damage":vec![1;n],
            "Kills":vec![1;n],"TTK":vec![0;n],"TBK":vec![0;n],"DistanceTraveled":vec![0;n]}).to_string()
    }
    fn target()->HistoryTarget{
        HistoryTarget::Legacy{fight:"a".into(),slot:1,revision:1,board:"Normal".into(),name:"x.json".into()}
    }
    #[test]
    fn independent_contexts_do_not_discard_each_others_checkpoints() {
        let d=tempfile::tempdir().unwrap();let path=d.path().join("game");
        let one=Store::at(d.path(),"account",&path,Some("a")).unwrap();
        let first=snapshot(&[1]);one.save(&target(),&first).unwrap();
        assert!(Store::at(d.path(),"account",&path,Some("a")).is_err());
        for (token,source,m) in [("account",path.clone(),None),("account",path.clone(),Some("b")),
            ("account",d.path().join("another installation"),Some("a")),("other",path.clone(),Some("a"))]{
            let other=Store::at(d.path(),token,&source,m).unwrap();
            assert!(other.load(&target()).unwrap().is_none());
            other.retain(&[]).unwrap();
        }
        drop(one);
        let a=Store::at(d.path(),"account",&path,Some("a")).unwrap();
        assert_eq!(a.load(&target()).unwrap(),Some(first));
        a.retain(&[]).unwrap();assert!(a.load(&target()).unwrap().is_none());
    }
    struct Mock{fail:bool, rev:u32, sent:Vec<Value>}
    impl WatchTransport for Mock {
        fn manifest(&mut self,_:&Value)->Result<Manifest>{
            Ok(serde_json::from_value(json!({"profile":{"nickname":"Fixture","elo":null,"division":null,"status":"ACTIVE"},
                "match":{"id":"a","week":1,"state":"LIVE","cutoff":"2099-01-01","opponents":[],"scenarios":[]},
                "targets":[{"slot":1,"revision":self.rev,"filename":"x.json","board":"Normal"}]}))?)
        }
        fn observe(&mut self,r:&Value)->Result<Observation>{
            self.sent.push(serde_json::from_str(r["raw"].as_str().unwrap())?);
            if self.fail{return Err("Connection failed".into());}
            Ok(Observation{state:"UNCHANGED".into(),new_runs:0,score:None})
        }
    }
    #[test]
    fn cold_restart_retries_first_before_appended_history_and_never_replays_stale_revision(){
        for (rev,want) in [(1,vec![json!([1]),json!([1,2])]),(2,vec![json!([1,2])])]{
            let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("Trainer/Statistics/Normal");
            fs::create_dir_all(&path).unwrap();
            let dirs=HistoryDirs::open(&path.canonicalize().unwrap()).unwrap();
            let q=tmp.path().join("app-state");
            let r=|m:&mut Mock, ticks:usize|{
                let s=Store::at(&q,"test",&dirs.statistics_path,None).unwrap();
                let stop=AtomicBool::new(false);let mut n=0;
                watch_with_outbox(&dirs,None,&stop,m,|_|{},|_|{},|_|{},|s,_|{n+=1;if n>=ticks{s.store(true,Ordering::Relaxed);}},Some(s)).unwrap();
            };
            fs::write(path.join("x.json"),snapshot(&[1])).unwrap();
            let mut old=Mock{fail:true,rev:1,sent:vec![]};r(&mut old,1);
            assert_eq!(old.sent.iter().map(|v|v["Score"].clone()).collect::<Vec<_>>(),[json!([1])]);
            fs::write(path.join("x.json"),snapshot(&[1,2])).unwrap();
            let mut new=Mock{fail:false,rev,sent:vec![]};r(&mut new,4);
            assert_eq!(new.sent.iter().map(|v|v["Score"].clone()).collect::<Vec<_>>(),want);
            let clean=Store::at(&q,"test",&dirs.statistics_path,None).unwrap();
            assert!(clean.load(&target()).unwrap().is_none());
        }
    }
}
