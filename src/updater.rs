//! Stable releases only. No league credentials, no shell, no silent installation.
use eframe::egui;
use reqwest::{blocking::Client, redirect::Policy};
use serde::Deserialize;
use sha2::{Digest,Sha256};
use std::{io::{Read,Write},sync::mpsc,thread,time::{Duration,Instant}};

const REPO:&str="https://github.com/143kmh/143-octagon-sync/releases";
const API:&str="https://api.github.com/repos/143kmh/143-octagon-sync/releases/latest";
const MAX_ASSET:u64=128*1024*1024;
const CHECK_INTERVAL:Duration=Duration::from_secs(6*60*60);
#[derive(Deserialize)]
struct Release { tag_name:String, draft:bool, prerelease:bool, assets:Vec<Asset> }
#[derive(Deserialize)]
struct Asset {name:String,browser_download_url:String,size:u64,digest:Option<String>}
#[derive(Clone,Debug)]
struct Available {tag:String,url:String,size:u64,digest:String}
fn version(s:&str)->Option<[u64;3]>{
    let mut it=s.split('.');
    fn part(s:&str)->Option<u64>{if s.is_empty()||(s.len()>1&&s.starts_with('0'))||!s.bytes().all(|b|b.is_ascii_digit()){return None;}s.parse().ok()}
    let v=[part(it.next()?)?,part(it.next()?)?,part(it.next()?)?];
    if it.next().is_some(){None}else{Some(v)}
}
fn asset_name()->Option<&'static str>{
    if !cfg!(target_arch="x86_64"){return None;}
    if cfg!(windows){Some("octagon-sync-windows-x64-setup.exe")}
    else if cfg!(target_os="linux"){Some("octagon-sync-linux-x64")}else{None}
}
fn client()->super::Result<Client>{
    Ok(Client::builder().user_agent(concat!("143-octagon-sync/",env!("CARGO_PKG_VERSION")))
        .https_only(true).no_proxy().timeout(Duration::from_secs(120))
        .redirect(Policy::custom(|a|{
            let u=a.url();
            if a.previous().len()>=5||u.scheme()!="https"||!u.username().is_empty()||u.password().is_some()||u.port().is_some()||
                !matches!(u.host_str(),Some("github.com"|"release-assets.githubusercontent.com"|"objects.githubusercontent.com")){a.error("Unexpected update redirect")}
            else{a.follow()}
        })).build()?)
}
fn choose(r:Release,current:&str,name:&str)->super::Result<Option<Available>>{
    if r.draft||r.prerelease{return Ok(None);}
    let Some(v)=r.tag_name.strip_prefix('v').and_then(version) else{return Ok(None);};
    let current=version(current).ok_or("Invalid current version")?;
    if v<=current{return Ok(None);}
    let url=format!("{REPO}/download/{}/{name}",r.tag_name);
    let a=r.assets.into_iter().find(|a|a.name==name&&a.browser_download_url==url).ok_or("No platform update asset")?;
    let digest=a.digest.as_deref().and_then(|d|d.strip_prefix("sha256:")).filter(|d|d.len()==64&&d.bytes().all(|b|b.is_ascii_hexdigit())).ok_or("Missing SHA-256 asset digest")?;
    if a.size==0||a.size>MAX_ASSET{return Err("Invalid update size".into());}
    Ok(Some(Available{tag:r.tag_name,url,size:a.size,digest:digest.to_ascii_lowercase()}))
}
fn check()->super::Result<Option<Available>>{
    let Some(name)=asset_name() else{return Ok(None);};
    let response=client()?.get(API).header("Accept","application/vnd.github+json").send().map_err(reqwest::Error::without_url)?;
    if response.status()==reqwest::StatusCode::NOT_FOUND{return Ok(None);}
    let mut bytes=Vec::new();response.error_for_status().map_err(reqwest::Error::without_url)?.take(1024*1024+1).read_to_end(&mut bytes)?;
    if bytes.len()>1024*1024{return Err("Release metadata too large".into());}
    choose(serde_json::from_slice(&bytes)?,env!("CARGO_PKG_VERSION"),name)
}
fn copy_verified(source: impl Read, file: &mut impl Write, size: u64, digest: &str) -> super::Result<()> {
    let mut reader=source.take(size+1);
    let mut hash=Sha256::new(); let mut count=0u64; let mut buf=[0u8;65536];
    loop {
        let n=reader.read(&mut buf)?;
        if n==0 {break;}
        count+=n as u64;
        if count>size {return Err("Update exceeds expected size".into());}
        hash.update(&buf[..n]); file.write_all(&buf[..n])?;
    }
    if count!=size||format!("{:x}",hash.finalize())!=digest {return Err("Update SHA-256 or size mismatch".into());}
    Ok(())
}
fn download(a:&Available,file:&mut std::fs::File)->super::Result<()>{
    // reqwest's URL can contain a signed asset query; never expose it in the UI.
    let response=client()?.get(&a.url).send().map_err(reqwest::Error::without_url)?
        .error_for_status().map_err(reqwest::Error::without_url)?;
    copy_verified(response,file,a.size,&a.digest)?;
    file.sync_all()?;Ok(())
}
#[cfg(target_os="linux")]
fn updated_mode(previous:u32)->u32 {
    // Respect private installations; do not inherit special privilege bits.
    previous & 0o777
}
fn install(a:&Available)->super::Result<()>{
    #[cfg(windows)]{
        let dir=tempfile::tempdir()?;
        let path=dir.path().join("octagon-sync-windows-x64-setup.exe");
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        download(a,&mut file)?;drop(file);
        // Keep the verified setup until it has finished; never invoke a shell.
        std::process::Command::new(&path).spawn()?;
        let _=dir.keep();
        return Ok(());
    }
    #[cfg(target_os="linux")]{
        use std::os::unix::fs::PermissionsExt;
        let path=std::fs::canonicalize(std::env::current_exe()?)?;
        let parent=path.parent().ok_or("No executable directory")?;
        let mut tmp=tempfile::NamedTempFile::new_in(parent)?;
        download(a,tmp.as_file_mut())?;
        tmp.as_file().set_permissions(std::fs::Permissions::from_mode(updated_mode(std::fs::metadata(&path)?.permissions().mode())))?;
        tmp.as_file().sync_all()?;
        tmp.persist(&path)?;
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err("Unsupported update platform".into())
}
enum Event{Checked(std::result::Result<Option<Available>,String>),Installed(std::result::Result<(),String>)}
pub struct Updates{rx:Option<mpsc::Receiver<Event>>,available:Option<Available>,next:Instant,status:String,installing:bool,close:bool}
impl Updates{
    pub fn new()->Self{Self{rx:None,available:None,next:Instant::now(),status:String::new(),installing:false,close:false}}
    fn start_check(&mut self){if self.rx.is_some(){return;}let(tx,rx)=mpsc::channel();self.rx=Some(rx);self.next=Instant::now()+CHECK_INTERVAL;thread::spawn(move||{let _=tx.send(Event::Checked(check().map_err(|e|e.to_string())));});}
    pub fn poll(&mut self,ctx:&egui::Context){
        if self.rx.is_none()&&Instant::now()>=self.next&&!self.close{self.start_check();}
        if let Some(rx)=&self.rx{
            match rx.try_recv(){
                Ok(Event::Checked(result))=>{self.rx=None;match result{Ok(a)=>{self.available=a;self.status.clear();},Err(e)=>self.status=format!("Update check failed: {e}")}},
                Ok(Event::Installed(result))=>{self.rx=None;self.installing=false;match result{Ok(())=>self.close=true,Err(e)=>self.status=format!("Update failed: {e}")}},
                Err(mpsc::TryRecvError::Disconnected)=>{self.rx=None;self.installing=false;self.status="Update worker stopped".into();},
                Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(250)),
            }
        }else{ctx.request_repaint_after(self.next.saturating_duration_since(Instant::now()).min(Duration::from_secs(60)));}
    }
    pub fn ui(&mut self,ui:&mut egui::Ui,idle:bool)->bool{
        ui.horizontal_wrapped(|ui|{
            if let Some(a)=&self.available{
                ui.label(format!("Update {} available",a.tag));
                if ui.add_enabled(idle&&self.rx.is_none(),egui::Button::new("Install update")).clicked(){
                    let a=a.clone();let(tx,rx)=mpsc::channel();self.rx=Some(rx);self.installing=true;self.status.clear();
                    thread::spawn(move||{let _=tx.send(Event::Installed(install(&a).map_err(|e|e.to_string())));});
                }
                if !idle{ui.label("Stop sync to update.");}
            }
            if self.installing{ui.label("Downloading and verifying…");}
            else if self.rx.is_some(){ui.label("Checking updates…");}
            else if ui.button("Check updates").clicked(){self.start_check();}
            if !self.status.is_empty(){ui.label(&self.status);}
        });
        self.close
    }
    pub fn should_close(&self)->bool{self.close}
    pub fn busy(&self)->bool{self.installing||self.close}
}
#[cfg(test)]
mod tests{
    use super::*;
    fn release(tag:&str,digest:Option<&str>)->Release{Release{tag_name:tag.into(),draft:false,prerelease:false,assets:vec![Asset{name:"test".into(),browser_download_url:format!("{REPO}/download/{tag}/test"),size:3,digest:digest.map(str::to_owned)}]}}
    #[test]
    fn stream_accepts_complete_asset_and_refuses_partial_delivery() {
        let data=b"local update fixture";
        let digest=format!("{:x}",Sha256::digest(data));
        let mut written=Vec::new();
        copy_verified(&data[..],&mut written,data.len() as u64,&digest).unwrap();
        assert_eq!(written,data);
        assert!(copy_verified(&data[..3],&mut Vec::new(),data.len() as u64,&digest).is_err());
        assert!(copy_verified(&data[..],&mut Vec::new(),3,&digest).is_err());
        assert!(copy_verified(&data[..],&mut Vec::new(),data.len() as u64,&"0".repeat(64)).is_err());
    }
    #[cfg(target_os="linux")]
    #[test]
    fn update_keeps_the_installation_access_mode() {
        for (input,expected) in [(0o100700,0o700),(0o100750,0o750),(0o100755,0o755),(0o104755,0o755)] {
            assert_eq!(updated_mode(input),expected);
        }
    }
    #[test]
    fn only_new_stable_and_verified(){
        let digest=format!("sha256:{}","a".repeat(64));
        assert!(choose(release("v0.1.2",Some(&digest)),"0.1.1","test").unwrap().is_some());
        assert!(choose(release("v0.1.1",None),"0.1.1","test").unwrap().is_none());
        assert!(choose(release("v0.1.2-beta",Some(&digest)),"0.1.1","test").unwrap().is_none());
        assert!(choose(release("v0.1.2",None),"0.1.1","test").is_err());
        let mut r=release("v0.1.2",Some(&digest));r.assets[0].browser_download_url="https://example.com/test".into();
        assert!(choose(r,"0.1.1","test").is_err());
    }
}
