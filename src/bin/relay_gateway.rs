//! 143-owned, fixed-target RFC 9458 gateway.
#[path="../relay_wire.rs"] mod wire;
use axum::{body::{to_bytes, Body}, extract::State, http::{header, Request, StatusCode as Code},
    response::Response, routing::post, Router};
use ohttp::{hpke::{Aead, Kdf, Kem}, KeyConfig, Server, SymmetricSuite};
use sha2::{Digest, Sha256};
use std::{collections::{HashSet, VecDeque}, fs::{self, OpenOptions}, io::{Read, Write},
    path::Path, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tokio::sync::Semaphore;
use zeroize::Zeroizing;
const PRIMARY: &str = "https://143aim.club/api/octagon/desktop";
const CONCURRENCY: usize = 16;
const REPLAY_CAPACITY: usize = 8192;
const RETAIN: Duration = Duration::from_secs(wire::FRESHNESS * 2);
#[derive(Default)]
struct Replay { seen: HashSet<[u8;32]>, age: VecDeque<([u8;32], Instant)> }
impl Replay {
    fn record(&mut self, tag:[u8;32], now:Instant)->Code {
        while self.age.front().is_some_and(|(_, at)|now.duration_since(*at)>=RETAIN) {
            if let Some((k,_))=self.age.pop_front(){self.seen.remove(&k);}
        }
        if self.seen.contains(&tag) { return Code::CONFLICT }
        if self.seen.len()>=REPLAY_CAPACITY { return Code::TOO_MANY_REQUESTS }
        self.seen.insert(tag);self.age.push_back((tag,now));Code::OK
    }
}
struct Gateway { keys: Vec<(u8, Server)>, replay: Mutex<Replay>, active: Semaphore,
    client: reqwest::Client, target: String }
fn derive(id:u8, seed:&[u8])->Result<Server,Box<dyn std::error::Error>>{
    Ok(Server::new(KeyConfig::derive(id,Kem::X25519Sha256,
        vec![SymmetricSuite::new(Kdf::HkdfSha256,Aead::Aes128Gcm)],seed)?)?)
}
fn init_key(path:&Path,id:u8)->Result<(),Box<dyn std::error::Error>>{
    let mut seed=Zeroizing::new([0u8;32]);
    getrandom::fill(&mut *seed).map_err(|_|"OS randomness unavailable")?;
    let mut opts=OpenOptions::new();opts.write(true).create_new(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;opts.mode(0o600);}
    let mut f=opts.open(path)?;f.write_all(&[id])?;f.write_all(&*seed)?;f.sync_all()?;
    println!("{}",hex::encode(derive(id,&*seed)?.config().encode()?));Ok(())
}
fn read_key(path:&Path)->Result<(u8,Server),Box<dyn std::error::Error>>{
    let m=fs::symlink_metadata(path)?;
    if !m.file_type().is_file()||m.len()!=33{return Err("Invalid relay private file".into())}
    #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;if m.permissions().mode()&0o077!=0{
        return Err("Relay private file permissions are too broad".into())
    }}
    let mut raw=Zeroizing::new(Vec::new());fs::File::open(path)?.take(34).read_to_end(&mut raw)?;
    if raw.len()!=33{return Err("Invalid relay key size".into())}
    Ok((raw[0],derive(raw[0],&raw[1..])?))
}
fn reply(code:Code,b:Body,ct:&'static str)->Response {
    Response::builder().status(code).header(header::CACHE_CONTROL,"no-store").header(header::CONTENT_TYPE,ct).body(b).unwrap()
}
fn empty(code:Code)->Response{reply(code,Body::empty(),"text/plain")}
async fn to_primary(s:&Gateway,auth:String,body:Vec<u8>)->(u16,Vec<u8>){
    let Ok(mut r)=s.client.post(&s.target).header(header::CONTENT_TYPE,"application/json")
        .header(header::AUTHORIZATION,auth).body(body).send().await else {return (502,Vec::new())};
    let code=r.status().as_u16();
    if (300..400).contains(&code){return (502,Vec::new())}
    let json=r.headers().get(header::CONTENT_TYPE).and_then(|x|x.to_str().ok()).is_some_and(|s|s.starts_with("application/json"));
    if !json{return if r.status().is_success(){(502,Vec::new())}else{(code,Vec::new())}}
    let mut out=Vec::new();
    loop {match r.chunk().await {
        Ok(Some(c)) if c.len()+out.len()<=wire::RESPONSE_JSON_LIMIT=>out.extend_from_slice(&c),
        Ok(None)=>return (code,out),
        _=>return(502,Vec::new()),
    }}
}
async fn handle(State(s):State<Arc<Gateway>>,req:Request<Body>)->Response {
    if req.uri().query().is_some()||req.headers().get(header::CONTENT_TYPE).and_then(|h|h.to_str().ok())!=Some(wire::REQUEST){
        return empty(Code::BAD_REQUEST)
    }
    let Ok(_permit)=s.active.try_acquire() else{return empty(Code::TOO_MANY_REQUESTS)};
    let enc=match tokio::time::timeout(Duration::from_secs(7),to_bytes(req.into_body(),wire::REQUEST_LIMIT)).await{
        Ok(Ok(b)) if !b.is_empty()=>b,
        Ok(Ok(_))=>return empty(Code::BAD_REQUEST),
        Ok(Err(_))=>return empty(Code::PAYLOAD_TOO_LARGE),
        Err(_)=>return empty(Code::REQUEST_TIMEOUT),
    };
    let Some((_,k))=s.keys.iter().find(|(id,_)|*id==enc[0]) else{return empty(Code::BAD_REQUEST)};
    let Ok((raw,ctx))=k.decapsulate(&enc) else{return empty(Code::BAD_REQUEST)};
    let raw=Zeroizing::new(raw);
    let Some(now)=wire::now() else{return empty(Code::SERVICE_UNAVAILABLE)};
    let (code,body)=if let Some((auth,json))=wire::request_parts(&raw,now) {
        let admitted=s.replay.lock().map(|mut r|r.record(Sha256::digest(&enc).into(),Instant::now()))
            .unwrap_or(Code::SERVICE_UNAVAILABLE);
        if admitted==Code::OK{to_primary(&s,auth,json).await}else{(admitted.as_u16(),Vec::new())}
    }else{(400,Vec::new())};
    let Some(clear)=wire::make_reply(code,&body) else{return empty(Code::BAD_GATEWAY)};
    let Ok(data)=ctx.encapsulate(&clear) else{return empty(Code::BAD_GATEWAY)};
    if data.len()>wire::RESPONSE_LIMIT{return empty(Code::BAD_GATEWAY)}
    reply(Code::OK,Body::from(data),wire::RESPONSE)
}
fn router(s:Arc<Gateway>)->Router{Router::new().route(wire::PATH,post(handle)).with_state(s)}
#[tokio::main]
async fn main()->Result<(),Box<dyn std::error::Error>> {
    ohttp::init();
    let args:Vec<_>=std::env::args().skip(1).collect();
    match args.as_slice(){
        [cmd,p,id] if cmd=="init-key"=>return init_key(Path::new(p),id.parse()?),
        [cmd,p] if cmd=="public-config"=>{println!("{}",hex::encode(read_key(Path::new(p))?.1.config().encode()?));return Ok(())}
        []=>{}
        _=>return Err("Usage: [init-key <new private file> <id> | public-config <private file>]".into()),
    }
    let mut keys=vec![read_key(Path::new(&std::env::var("OCTAGON_RELAY_KEY_FILE")?))?];
    if let Ok(p)=std::env::var("OCTAGON_RELAY_PREVIOUS_KEY_FILE"){
        let old=read_key(Path::new(&p))?;if old.0==keys[0].0{return Err("Rotation requires distinct key IDs".into())}
        keys.push(old);
    }
    let bind=std::env::var("OCTAGON_RELAY_BIND").unwrap_or_else(|_|"127.0.0.1:8080".into());
    let s=Arc::new(Gateway{keys,replay:Mutex::new(Replay::default()),active:Semaphore::new(CONCURRENCY),
        client:reqwest::Client::builder().no_proxy().https_only(true).redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4)).timeout(Duration::from_secs(9)).build()?,target:PRIMARY.into()});
    let socket=tokio::net::TcpListener::bind(bind).await?;
    eprintln!("Octagon encrypted relay initialized");
    axum::serve(socket,router(s)).await?;Ok(())
}
#[cfg(test)]
mod tests{
  use super::*;
  use std::sync::atomic::{AtomicUsize,Ordering};
  #[tokio::test]
  async fn fixed_scope_replay_freshness_and_response_auth(){
    let token="a".repeat(64);let cnt=Arc::new(AtomicUsize::new(0));let reqs=cnt.clone();
    let api=Router::new().route("/api/octagon/desktop",post(move|r:Request<Body>|{
      let reqs=reqs.clone();
      async move{
        assert_eq!(r.headers()["authorization"],format!("Bearer {}","a".repeat(64)));assert!(r.headers().get("cookie").is_none());
        assert_eq!(to_bytes(r.into_body(),1024).await.unwrap().as_ref(),b"{\"action\":\"manifest\"}");
        reqs.fetch_add(1,Ordering::SeqCst);reply(Code::OK,Body::from(r#"{"test":true}"#),"application/json")
      }
    }));
    let sock=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let target=format!("http://{}/api/octagon/desktop",sock.local_addr().unwrap());
    let a=tokio::spawn(async move{axum::serve(sock,api).await.unwrap()});
    ohttp::init();let k=derive(23,&[9;32]).unwrap();let config=k.config().encode().unwrap();
    let s=Arc::new(Gateway{keys:vec![(23,k)],replay:Mutex::new(Replay::default()),active:Semaphore::new(16),
        client:reqwest::Client::builder().no_proxy().build().unwrap(),target});
    let sock=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",sock.local_addr().unwrap());
    let g=tokio::spawn(async move{axum::serve(sock,router(s)).await.unwrap()});
    let c=reqwest::Client::builder().no_proxy().build().unwrap();
    let send=|payload:Vec<u8>|c.post(format!("{base}{}",wire::PATH)).header(header::CONTENT_TYPE,wire::REQUEST).body(payload).send();
    let now=wire::now().unwrap();
    let plaintext=wire::make_request(&token,br#"{"action":"manifest"}"#,now).unwrap();
    let (enc,ctx)=ohttp::ClientRequest::from_encoded_config(&config).unwrap().encapsulate(&plaintext).unwrap();
    assert!(!enc.windows(64).any(|v|v==token.as_bytes()));
    let r=send(enc.clone()).await.unwrap();assert_eq!(r.status(),200);assert_eq!(r.headers()["content-type"],wire::RESPONSE);
    let encrypted=r.bytes().await.unwrap();let clear=ctx.decapsulate(&encrypted).unwrap();
    assert_eq!(wire::reply_parts(&clear).unwrap(),(200,br#"{"test":true}"#.to_vec()));
    assert_eq!(send(enc).await.unwrap().status(),200);
    assert_eq!(cnt.load(Ordering::SeqCst),1);
    let stale=wire::make_request(&token,b"{}",now-wire::FRESHNESS-5).unwrap();
    let (enc,ctx)=ohttp::ClientRequest::from_encoded_config(&config).unwrap().encapsulate(&stale).unwrap();
    assert_eq!(wire::reply_parts(&ctx.decapsulate(&send(enc).await.unwrap().bytes().await.unwrap()).unwrap()).unwrap().0,400);
    assert_eq!(c.get(format!("{base}/api/auth/steam")).send().await.unwrap().status(),404);
    assert_eq!(cnt.load(Ordering::SeqCst),1);a.abort();g.abort();
  }
}
