//! Audit fixtures for the same watch loop used by the CLI and GUI.
use super::*;
use crate::{AtomicBool, HistoryDirs, Manifest, Observation, Ordering, WatchTransport, watch_with_outbox};
use serde_json::{Value, json};
use std::path::Path;
fn history(v:u32)->String {
    json!({"Date":["12/19/2026"],"Score":[v],"ExtraScore":[0],"Accuracy":[100],"CriticalRate":[0],
        "Damage":[1],"Kills":[1],"TTK":[0],"TBK":[0],"DistanceTraveled":[0]}).to_string()
}
fn target(slot:u8)->HistoryTarget { HistoryTarget::Legacy{fight:"test".into(),slot,revision:1,board:"Normal".into(),name:format!("{slot}.json")} }
struct Api { slots:Vec<u8>, receipt:&'static str, seen:Vec<u64> }
impl WatchTransport for Api {
    fn manifest(&mut self,_:&Value)->Result<Manifest>{
        Ok(serde_json::from_value(json!({"profile":{"nickname":"Fixture","status":"ACTIVE"},
            "match":{"id":"test","week":1,"state":"LIVE","cutoff":"2099","opponents":[],"scenarios":[]},
            "targets":self.slots.iter().map(|s|json!({"slot":s,"revision":1,"board":"Normal","filename":format!("{s}.json")})).collect::<Vec<_>>()}))?)
    }
    fn observe(&mut self,b:&Value)->Result<Observation>{
        self.seen.push(b["slot"].as_u64().unwrap());
        if self.receipt=="UNKNOWN_WEEKLY"{return Ok(serde_json::from_value(json!({"state":"COUNTED","newRuns":1,"score":"101","weekly":[{"state":"FUTURE_STATE"}]}))?);}
        if self.receipt=="MIXED"{return Ok(serde_json::from_value(json!({"state":"COUNTED","newRuns":1,"score":"100","weekly":[{"state":"AMBIGUOUS"}]}))?);}
        if self.receipt=="409"{return Err("HTTP 409".into());}
        Ok(Observation{state:self.receipt.into(),new_runs:0,score:None,review:Default::default()})
    }
}
fn setup()->(tempfile::TempDir,HistoryDirs,Store) {
    let tmp=tempfile::tempdir().unwrap(); let normal=tmp.path().join("Trainer/Statistics/Normal");
    fs::create_dir_all(&normal).unwrap();
    for i in 1..=2 { fs::write(normal.join(format!("{i}.json")),history(i)).unwrap(); }
    let dirs=HistoryDirs::open(&normal.canonicalize().unwrap()).unwrap();
    let store=Store::at(&tmp.path().join("state"),"fixture",&dirs.statistics_path,None).unwrap(); (tmp,dirs,store)
}
fn tick(dirs:&HistoryDirs,store:Store,api:&mut Api)->Result<Vec<String>> {
    let stop=AtomicBool::new(false);let mut log=vec![];
    watch_with_outbox(dirs,None,&stop,api,|s|log.push(s),|_|{},|_|{},|s,_|s.store(true,Ordering::Relaxed),Some(store))?;
    Ok(log)
}
fn review_has(root:&Path,expected:&str)->bool {
    fs::read_dir(root.join("review")).ok().into_iter().flatten().flatten().any(|e|
        fs::read_to_string(e.path()).is_ok_and(|v|v==expected))
}
#[test]
fn disappeared_target_preserves_unreceipted_snapshot_but_never_uploads_it(){
    let (_tmp,dirs,s)=setup();let root=s.0.clone();let raw=history(9);
    s.save(&target(1),&raw).unwrap();
    let mut a=Api{slots:vec![2],receipt:"UNCHANGED",seen:vec![]};
    let log=tick(&dirs,s,&mut a).unwrap();
    assert_eq!(a.seen,[2]);assert!(review_has(&root,&raw),"source did not survive manifest change");
    assert!(log.iter().any(|s|s.contains("review")));
}
#[test]
fn damaged_pending_for_one_target_does_not_stop_healthy_targets(){
    let (_tmp,dirs,s)=setup();let path=s.0.join(key(&target(1)).unwrap());fs::write(&path,b"{").unwrap();
    let mut a=Api{slots:vec![1,2],receipt:"UNCHANGED",seen:vec![]};
    let log=tick(&dirs,s,&mut a).unwrap();assert_eq!(a.seen,[2]);
    assert_eq!(fs::read(&path).unwrap(),b"{");assert!(log.iter().any(|s|s.contains("recovery")));
}
#[test]
fn unrecognized_receipt_does_not_acknowledge_snapshot(){
    let (_tmp,dirs,s)=setup();let path=s.0.join(key(&target(1)).unwrap());
    let mut a=Api{slots:vec![1],receipt:"UNKNOWN_FUTURE_STATUS",seen:vec![]};tick(&dirs,s,&mut a).unwrap();
    assert!(path.is_file(),"unrecognized reply erased evidence");
}
#[test]
fn ambiguous_and_refused_snapshot_retained_for_review(){
    for state in ["AMBIGUOUS","409","MIXED","UNKNOWN_WEEKLY"] {
        let (_tmp,dirs,s)=setup();let root=s.0.clone();
        let mut a=Api{slots:vec![1],receipt:state,seen:vec![]};
        let log=tick(&dirs,s,&mut a).unwrap();
        assert_eq!(root.join(key(&target(1)).unwrap()).exists(),state=="409","only inconclusive conflict remains pending");
        assert!(review_has(&root,&history(1)),"no evidence after {state}");assert!(log.iter().any(|s|s.contains("review")));
    }
}
#[test]
fn review_repeats_are_deduplicated_and_retention_is_bounded() {
    let (_temp,_dirs,s)=setup();let t=target(1);
    let raw=history(1);s.save(&t,&raw).unwrap();s.review(&t,&raw,"refused").unwrap();
    s.save(&t,&raw).unwrap();s.review(&t,&raw,"refused").unwrap();
    let files=||fs::read_dir(s.0.join("review")).unwrap().flatten()
        .map(|e|e.path()).collect::<Vec<_>>();
    assert_eq!(files().len(),1);
    let f=fs::OpenOptions::new().write(true).open(&files()[0]).unwrap();
    f.set_modified(std::time::SystemTime::now()-REVIEW_AGE-std::time::Duration::from_secs(60)).unwrap();
    assert_eq!(s.sweep().unwrap(),1);
    for i in 0..REVIEW_MAX+2 {
        let raw=history(i as u32);s.save(&t,&raw).unwrap();s.review(&t,&raw,"retired").unwrap();
    }
    assert_eq!(files().len(),REVIEW_MAX);assert!(s.load(&t).unwrap().is_none());
}
const CRASH_FIXTURE:&str="OCTAGON_LOCAL_AUDIT_CRASH_FIXTURE";
#[test]
#[ignore = "subprocess fixture; invoked by recovery_after_real_process_exit_before_receipt"]
fn crash_child_before_ack(){
    let Some(root)=std::env::var_os(CRASH_FIXTURE) else{return};
    let p=Path::new(&root);
    let dirs=HistoryDirs::open(&p.join("Trainer/Statistics/Normal").canonicalize().unwrap()).unwrap();
    let s=Store::at(&p.join("state"),"fixture",&dirs.statistics_path,None).unwrap();
    struct Crash(Api);
    impl WatchTransport for Crash {
        fn manifest(&mut self,b:&Value)->Result<Manifest>{self.0.manifest(b)}
        fn observe(&mut self,_:&Value)->Result<Observation>{
            // The network request has left the worker; no receipt or cleanup is possible.
            std::process::exit(87)
        }
    }
    watch_with_outbox(&dirs,None,&AtomicBool::new(false),&mut Crash(Api{slots:vec![1],receipt:"",seen:vec![]}),
        |_|{},|_|{},|_|{},|_,_|panic!("missing synthetic target"),Some(s)).unwrap();
}
#[test]
fn recovery_after_real_process_exit_before_receipt() {
    let(tmp,dirs,s)=setup();drop(s);
    let child=std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored","--exact","outbox::recovery_audit_tests::crash_child_before_ack"])
        .env(CRASH_FIXTURE,tmp.path()).output().unwrap();
    assert_eq!(child.status.code(),Some(87));
    let s=Store::at(&tmp.path().join("state"),"fixture",&dirs.statistics_path,None).unwrap();
    assert_eq!(s.load(&target(1)).unwrap().as_deref(),Some(history(1).as_str()));
    fs::remove_file(tmp.path().join("Trainer/Statistics/Normal/1.json")).unwrap();
    let path=s.0.join(key(&target(1)).unwrap());
    let mut a=Api{slots:vec![1],receipt:"UNCHANGED",seen:vec![]};
    tick(&dirs,s,&mut a).unwrap();
    assert_eq!(a.seen,[1]);assert!(!path.exists());
}

#[cfg(windows)]
#[test]
fn redirected_windows_profile_over_max_path_can_persist_and_retire(){
    let temp=tempfile::tempdir().unwrap();
    let mut deep=temp.path().to_owned();for _ in 0..5 {deep.push("fixture-redirected-windows-profile-012345678901234567890123456789");}
    let s=Store::at(&deep,"fixture",Path::new("game"),None).unwrap();
    let t=target(1);let raw=history(1);s.save(&t,&raw).unwrap();
    s.review(&t,&raw,"retired").unwrap();assert!(review_has(&s.0,&raw));
}

#[cfg(unix)]
#[test]
fn former_writer_releases_lease_even_if_descriptor_was_duplicated(){
    let (tmp,dirs,s)=setup();
    // A duplicate refers to the same kernel open file description, like an fd
    // inherited during fork-before-exec. It must not hold a finished writer's lease.
    let inherited=s.1.try_clone().unwrap();
    assert!(Store::at(&tmp.path().join("state"),"fixture",&dirs.statistics_path,None).is_err());
    drop(s);
    let new=Store::at(&tmp.path().join("state"),"fixture",&dirs.statistics_path,None).unwrap();
    drop(inherited);
    assert!(Store::at(&tmp.path().join("state"),"fixture",&dirs.statistics_path,None).is_err());
    drop(new);
}
#[test]
fn changed_source_while_pending_is_review_only_and_requires_current_manifest(){
    use std::cell::Cell;
    for manifest_down in [false,true]{
        let (tmp,dirs,s)=setup();let root=s.0.clone();let path=tmp.path().join("Trainer/Statistics/Normal/1.json");
        let should_send=Cell::new(true);
        struct Delayed<'a>{api:Api,calls:usize,manifest_down:bool,ready:&'a Cell<bool>,raw:Vec<String>}
        impl WatchTransport for Delayed<'_>{
            fn manifest(&mut self,b:&Value)->Result<Manifest>{
                self.calls+=1;if self.manifest_down&&self.calls==2{return Err("Connection failed".into());}self.api.manifest(b)
            }
            fn ready_to_observe(&self)->bool{self.ready.get()}
            fn observe(&mut self,b:&Value)->Result<Observation>{
                self.raw.push(b["raw"].as_str().unwrap().to_owned());
                if self.raw.len()==1{return Err("Connection failed".into())}self.api.observe(b)
            }
        }
        let mut api=Delayed{api:Api{slots:vec![1],receipt:"UNCHANGED",seen:vec![]},calls:0,manifest_down,ready:&should_send,raw:vec![]};
        let old=history(1);let mut row:Value=serde_json::from_str(&old).unwrap();
        for(v,a) in row.as_object_mut().unwrap(){let a=a.as_array_mut().unwrap();a.push(if v=="Score"{json!(2)}else{a[0].clone()});}
        let next=row.to_string();
        let stop=AtomicBool::new(false);let mut n=0;
        watch_with_outbox(&dirs,None,&stop,&mut api,|_|{},|_|{},|_|{},|flag,_|{
            n+=1;match n {1=>{fs::write(&path,&next).unwrap();should_send.set(false);},
                2=>{fs::write(&path,&old).unwrap();should_send.set(true);},5=>flag.store(true,Ordering::Relaxed),_=>{}}
        },Some(s)).unwrap();
        assert_eq!(api.raw,vec![old.clone(),old.clone()]);
        assert_eq!(review_has(&root,&next),!manifest_down,
            "keep a locally observed successor, never collect one without current authorization");
    }
}
