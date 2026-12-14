//! Optional UI. Network and history access share the CLI's scoped worker.
use super::{discovery,valid_token,watch_loop,request,Manifest,updater,HistoryDirs,manifest_request};
use eframe::egui;
use reqwest::{blocking::Client,redirect::Policy};
use serde::Deserialize;
use std::{collections::VecDeque,path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc},thread,time::Duration};
use base64::Engine;
#[cfg(windows)]
#[path="tray.rs"]
mod tray;
#[cfg(target_os="linux")]
#[path="tray_linux.rs"]
mod tray;

const SERVICE:&str="143 Octagon Sync";
const ACCOUNT:&str="personal-sync-token";
fn vault()->keyring::Result<keyring::Entry>{keyring::Entry::new(SERVICE,ACCOUNT)}
#[derive(Deserialize)]
struct Avatar {key:Option<String>,jpeg:Option<String>}
fn avatar(client:&Client,token:&str,key:Option<&str>)->Option<egui::ColorImage>{
    let key=key?;
    let data=request::<Avatar>(client,token,&serde_json::json!({"action":"avatar"})).ok()?;
    if data.key.as_deref()!=Some(key){return None;}
    let bytes=base64::engine::general_purpose::STANDARD.decode(data.jpeg?).ok()?;
    if bytes.len()>65536{return None;}
    let mut reader=image::ImageReader::with_format(std::io::Cursor::new(bytes),image::ImageFormat::Jpeg);
    let mut limits=image::Limits::default();
    limits.max_image_width=Some(256);limits.max_image_height=Some(256);limits.max_alloc=Some(2*1024*1024);
    reader.limits(limits);
    let rgba=reader.decode().ok()?.into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize,rgba.height() as usize],rgba.as_raw()))
}

enum Event {
    Line(String), Connected{token:String,manifest:Manifest,avatar:Option<egui::ColorImage>},
    Manifest(Manifest), Finished, InvalidToken,
}
struct App {
    #[cfg(windows)] startup:bool,
    relay:bool, offline:bool, mod_root:Option<PathBuf>, remove_confirm:bool,
    folder:Option<PathBuf>, candidates:Vec<PathBuf>, scanning:Option<mpsc::Receiver<Vec<PathBuf>>>,
    token_input:String, token:Option<String>, remember:bool, consent:bool,
    manifest:Option<Manifest>, avatar:Option<egui::TextureHandle>,
    log:VecDeque<String>, receiver:Option<mpsc::Receiver<Event>>,
    stop:Arc<AtomicBool>, syncing:bool, stopping:bool,
    updates:updater::Updates,
    #[cfg(any(windows,target_os="linux"))]
    tray:Option<tray::Tray>,
}
impl Default for App {
    fn default()->Self{
        Self{#[cfg(windows)] startup:super::startup::enabled(),
            relay:false,offline:false,mod_root:None,remove_confirm:false,folder:None,candidates:Vec::new(),scanning:None,
            token_input:String::new(),token:None,remember:false,consent:false,
            manifest:None,avatar:None,log:VecDeque::new(),receiver:None,
            stop:Arc::new(AtomicBool::new(false)),syncing:false,stopping:false,updates:updater::Updates::new(),
            #[cfg(any(windows,target_os="linux"))]
            tray:None}
    }
}
impl App {
    fn line(&mut self,text:String){if self.log.len()>=200{self.log.pop_front();}self.log.push_back(text);}
    fn connect(&mut self,restore:bool){
        if self.receiver.is_some(){return;}
        let input=if restore{String::new()}else{std::mem::take(&mut self.token_input)};
        let remember=self.remember;
        let (tx,rx)=mpsc::channel();self.receiver=Some(rx);self.syncing=false;
        thread::spawn(move||{
            let token=if restore{
                match vault().and_then(|v|v.get_password()){
                    Ok(s)=>s,Err(keyring::Error::NoEntry)=>{let _=tx.send(Event::Line("No saved token. Paste a token to connect.".into()));let _=tx.send(Event::Finished);return;},
                    Err(_)=>{let _=tx.send(Event::Line("Credential vault unavailable; paste token manually.".into()));let _=tx.send(Event::Finished);return;}
                }
            }else{input};
            let token=token.trim().to_owned();
            let result=(||->super::Result<()>{
                if !valid_token(&token){return Err("Invalid token format".into());}
                let client=Client::builder().https_only(true).redirect(Policy::none()).no_proxy().timeout(Duration::from_secs(15)).build()?;
                let manifest=request::<Manifest>(&client,&token,&manifest_request(None))?;
                let picture=avatar(&client,&token,manifest.profile.avatar_key.as_deref());
                if !restore&&remember{
                    if vault().and_then(|v|v.set_password(&token)).is_err(){
                        let _=tx.send(Event::Line("Could not save token to system vault; session only.".into()));
                    }
                }
                let _=tx.send(Event::Connected{token,manifest,avatar:picture});
                Ok(())
            })();
            if let Err(e)=result{
                let _=tx.send(Event::Line(format!("Connection failed: {e}")));
                if e.to_string().starts_with("HTTP 401"){let _=tx.send(Event::InvalidToken);}
            }
            let _=tx.send(Event::Finished);
        });
    }
    fn refresh_fights(&mut self){
        if self.receiver.is_some(){return;}
        let Some(token)=self.token.clone() else{return;};
        let (tx,rx)=mpsc::channel();self.receiver=Some(rx);
        thread::spawn(move||{
            let result=(||->super::Result<Manifest>{
                let client=Client::builder().https_only(true).redirect(Policy::none()).no_proxy().timeout(Duration::from_secs(15)).build()?;
                request(&client,&token,&manifest_request(None))
            })();
            match result{
                Ok(m)=>{let _=tx.send(Event::Manifest(m));}
                Err(e)=>{let _=tx.send(Event::Line(format!("Fight refresh failed: {e}")));if e.to_string().starts_with("HTTP 401"){let _=tx.send(Event::InvalidToken);}}
            }
            let _=tx.send(Event::Finished);
        });
    }
    fn find_folders(&mut self, root:Option<PathBuf>){
        if self.scanning.is_some(){return;}
        self.consent=false;
        self.folder=None;
        self.candidates.clear();
        let (tx,rx)=mpsc::channel();
        self.scanning=Some(rx);
        thread::spawn(move||{
            let paths=match root{
                Some(root)=>discovery::find_from(&root),
                None=>discovery::discover(),
            };
            let _=tx.send(paths);
        });
    }
    fn drain_folders(&mut self){
        let Some(result)=self.scanning.as_ref().map(|rx|rx.try_recv()) else{return;};
        match result{
            Ok(paths)=>{
                self.scanning=None;
                match paths.as_slice(){
                    [only]=>self.folder=Some(only.clone()),
                    []=>self.line("Aimbeast Normal folder not found; choose your Steam library or Aimbeast folder.".into()),
                    _=>self.line("Multiple Aimbeast installations found; select the one you use.".into()),
                }
                self.candidates=paths;
            }
            Err(mpsc::TryRecvError::Disconnected)=>{
                self.scanning=None;
                self.line("Folder discovery stopped; choose the Steam or Aimbeast folder.".into());
            }
            Err(mpsc::TryRecvError::Empty)=>{}
        }
    }
    fn start(&mut self){
        if self.receiver.is_some()||!self.consent{return;}
        let Some(token)=self.token.clone() else{return;};
        if self.offline{
            let Some(root)=self.mod_root.clone() else{return;};
            let (tx,rx)=mpsc::channel();
            self.stop.store(false,Ordering::Relaxed);
            let stop=self.stop.clone();
            self.receiver=Some(rx);self.syncing=true;self.stopping=false;
            self.line("Offline sync started. Keep this client running while playing.".into());
            thread::spawn(move||{
                let result=super::offline::watch(&root,&token,&stop,|s|{let _=tx.send(Event::Line(s));},|m|{let _=tx.send(Event::Manifest(m.clone()));});
                if let Err(e)=result{
                    let _=tx.send(Event::Line(format!("Stopped: {e}")));
                    if e.to_string().contains("Token expired or revoked"){let _=tx.send(Event::InvalidToken);}
                }
                let _=tx.send(Event::Finished);
            });
            return;
        }
        let Some(folder)=self.folder.clone() else{return;};
        if discovery::canonical_normal(&folder).as_ref()!=Some(&folder){
            self.folder=None;
            self.consent=false;
            self.line("The Normal folder moved or changed. Choose it again.".into());
            return;
        }
        let dirs=match HistoryDirs::open(&folder){
            Ok(d)=>d,Err(_)=>{self.line("Cannot open selected directory.".into());return;}
        };
        let (tx,rx)=mpsc::channel();let tx2=tx.clone();
        self.stop.store(false,Ordering::Relaxed);let stop=Arc::clone(&self.stop);
        self.receiver=Some(rx);self.syncing=true;self.stopping=false;
        self.line("Sync started. Only current scenario histories are read.".into());
        thread::spawn(move||{
            let result=watch_loop(&dirs,None,&token,&stop,|line|{let _=tx.send(Event::Line(line));},|m|{let _=tx2.send(Event::Manifest(m.clone()));});
            if let Err(e)=result{
                let _=tx.send(Event::Line(format!("Stopped: {e}")));
                if e.to_string().contains("Token expired or revoked"){let _=tx.send(Event::InvalidToken);}
            }
            let _=tx.send(Event::Finished);
        });
    }
    fn forget(&mut self){
        if self.receiver.is_some(){return;}
        self.token=None;self.manifest=None;self.avatar=None;self.consent=false;self.token_input.clear();
        match vault().and_then(|v|v.delete_credential()){
            Ok(())|Err(keyring::Error::NoEntry)=>self.line("Disconnected; local credential removed.".into()),
            Err(_)=>self.line("Disconnected; could not remove saved credential. Revoke it on website.".into()),
        }
    }
    fn drain(&mut self,ctx:&egui::Context){
        let mut events=Vec::new();let mut done=false;
        if let Some(rx)=&self.receiver{
            loop{match rx.try_recv(){
                Ok(Event::Finished)=>{done=true;break;},
                Ok(event)=>events.push(event),
                Err(mpsc::TryRecvError::Empty)=>break,
                Err(mpsc::TryRecvError::Disconnected)=>{done=true;break;}
            }}
        }
        for e in events{match e{
            Event::Line(s)=>self.line(s),
            Event::Connected{token,manifest,avatar}=>{
                self.token_input.clear();self.token=Some(token);self.manifest=Some(manifest);
                self.avatar=avatar.map(|a|ctx.load_texture("steam-avatar",a,egui::TextureOptions::LINEAR));
                self.line("Account connected.".into());
            },
            Event::Manifest(m)=>{if self.manifest.as_ref().and_then(|x|x.profile.avatar_key.as_ref())!=m.profile.avatar_key.as_ref(){self.avatar=None;}self.manifest=Some(m);},
            Event::InvalidToken=>{self.token=None;self.manifest=None;self.avatar=None;self.consent=false;self.line("Token revoked or invalid. Generate a new token on the website.".into());},
            Event::Finished=>{}
        }}
        if done{
            if self.syncing{self.line("Sync stopped; no further uploads.".into());}
            self.receiver=None;self.syncing=false;self.stopping=false;
        }
    }
}
impl Drop for App{fn drop(&mut self){self.stop.store(true,Ordering::Relaxed);}}
impl eframe::App for App{
    fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
        self.drain(ctx);
        self.drain_folders();
        #[cfg(any(windows,target_os="linux"))]
        if let Some(tray)=&self.tray {
            if tray.quit.swap(false,Ordering::Relaxed){ctx.send_viewport_cmd(egui::ViewportCommand::Close);return;}
            if tray.show.swap(false,Ordering::Relaxed){ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));ctx.send_viewport_cmd(egui::ViewportCommand::Focus);}
        }
        if self.syncing&&self.stop.load(Ordering::Relaxed){self.stopping=true;}
        self.updates.poll(ctx);
        let active=self.receiver.is_some()||self.updates.busy();
        if active||self.scanning.is_some(){ctx.request_repaint_after(Duration::from_millis(250));}
        egui::CentralPanel::default().show(ctx,|ui|{
            egui::ScrollArea::vertical().id_salt("sync-window").show(ui,|ui|{
            ui.horizontal(|ui|{
                ui.heading(egui::RichText::new("143 OCTAGON").color(egui::Color32::from_rgb(207,174,105)).strong().size(23.0));
                ui.label(egui::RichText::new(concat!("SYNC / ",env!("CARGO_PKG_VERSION"))).small().weak());
            });
            if self.updates.ui(ui,!active){ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
            ui.label(if self.stopping{"STOPPING"}else if self.syncing{"SYNC ACTIVE"}else if active{"CONNECTING"}else if self.token.is_some(){"CONNECTED · sync stopped"}else{"OFFLINE"});
            ui.separator();
            if let Some(m)=&self.manifest{
                ui.horizontal(|ui|{
                    if let Some(a)=&self.avatar{ui.add(egui::Image::new((a.id(),egui::vec2(48.0,48.0))));}
                    ui.vertical(|ui|{
                        ui.heading(&m.profile.nickname);
                        ui.label(format!("{} · {} ELO · {}",m.profile.division.as_deref().unwrap_or("Unranked"),m.profile.elo.map(|n|n.to_string()).unwrap_or("—".into()),m.profile.status));
                    });
                });
                let extra=m.v2_fights.as_deref().unwrap_or(&[]);
                ui.horizontal(|ui|{ui.label(egui::RichText::new(format!("ACTIVE FIGHTS · {}",usize::from(m.fight.is_some())+extra.len())).strong());});
                if let Some(f)=&m.fight{
                    ui.group(|ui|{
                        ui.label(format!("REGULAR · WEEK {} · {}",f.week,f.state));
                        ui.heading(format!("vs {}",f.opponents.iter().map(|o|o.nickname.as_str()).collect::<Vec<_>>().join(" / ")));
                        ui.label(format!("Deadline: {}",f.cutoff));
                        for s in &f.scenarios{
                            ui.horizontal(|ui|{
                                ui.label(format!("{} · {}",s.slot,s.name));
                                ui.label(egui::RichText::new(s.score.as_deref().unwrap_or("—")).strong());
                            });
                            ui.label(egui::RichText::new(format!("{} · {}",s.category.as_deref().unwrap_or("Uncategorized"),if self.offline{f.mod_policy.as_deref().unwrap_or("Offline mode")}else if s.baseline{"Baseline recorded"}else{"Waiting for baseline"})).small().weak());
                        }
                        if f.scenarios.is_empty(){ui.label("Waiting for draft.");}
                    });
                }
                for f in extra{
                    ui.push_id(&f.id,|ui|ui.group(|ui|{
                        let mode=match f.mode.as_str(){"BLITZ_3"=>"BLITZ · 3H","BLITZ_12"=>"BLITZ · 12H","RAPID"=>"RAPID","CHAMPIONSHIP"=>"CHAMPIONSHIP",other=>other};
                        ui.label(egui::RichText::new(format!("{} · {}",mode,f.state)).color(egui::Color32::from_rgb(207,174,105)).strong());
                        ui.heading(format!("vs {}",f.opponent));
                        ui.label(format!("Deadline: {}",f.cutoff));
                        if f.state=="FINALIZING"{ui.label(format!("Grace deadline: {}",f.finalize_at));}
                        for s in &f.scenarios{
                            ui.separator();
                            ui.label(format!("{} · {} · {}",s.slot,s.name,s.play_mode.to_uppercase()));
                            ui.horizontal_wrapped(|ui|{
                                ui.label("You");
                                ui.label(egui::RichText::new(s.score.as_deref().unwrap_or("—")).strong());
                                ui.label("vs");
                                ui.label(egui::RichText::new(s.opponent_score.as_deref().unwrap_or("—")).strong());
                                ui.label(&f.opponent);
                            });
                            if s.cutoff!=f.cutoff{ui.label(egui::RichText::new(format!("Scenario deadline: {}",s.cutoff)).small().weak());}
                        }
                    }));
                }
                if m.v2_fights.is_none()&&m.v2_mod.is_some(){
                    ui.label("The server has not enabled multi-fight display yet. V2 score sync can still run.");
                }else if m.fight.is_none()&&extra.is_empty(){
                    ui.label("No active fight. When sync is running, the next fight is discovered automatically.");
                }
                let mut refresh=false;
                let mut forget=false;
                ui.horizontal(|ui|{
                    refresh=ui.add_enabled(!active,egui::Button::new("Refresh fights")).clicked();
                    forget=ui.add_enabled(!active,egui::Button::new("Disconnect / forget token")).clicked();
                });
                if forget{self.forget();}else if refresh{self.refresh_fights();}
            }else{
                ui.add_enabled_ui(!active,|ui|{
                    ui.label("Personal token from My Fight → Octagon Sync");
                    ui.add(egui::TextEdit::singleline(&mut self.token_input).password(true).desired_width(f32::INFINITY));
                    ui.checkbox(&mut self.remember,"Remember in system credential vault");
                    ui.horizontal(|ui|{
                        if ui.button("CONNECT").clicked(){self.connect(false);}
                        if ui.button("Retry saved token").clicked(){self.connect(true);}
                    });
                });
            }
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                #[cfg(windows)]
                if ui.checkbox(&mut self.startup,"Start with Windows").on_hover_text("Open Sync at sign-in. Uploads still require consent.").changed() && !super::startup::set(self.startup){
                    self.startup=super::startup::enabled();
                    self.line("Windows could not change the startup entry.".into());
                }
                ui.add_enabled_ui(!active,|ui|{
                    if ui.checkbox(&mut self.relay,"Try sync.143aim.club first").on_hover_text("Send the token and results to this alternate 143 endpoint. Fall back to 143aim.club on network errors.").changed(){
                        super::PRIMARY_FIRST.store(false,Ordering::Relaxed);
                        super::USE_RELAY.store(self.relay,Ordering::Relaxed);
                    }
                    #[cfg(windows)]
                    if ui.checkbox(&mut self.offline,"UE4SS · Play Offline").changed(){
                        self.consent=false;self.remove_confirm=false;
                    }
                });
            });
            if self.offline {
                ui.add_enabled_ui(!active,|ui|{
                    ui.label("Close the game. Select ue4ss in a separate Play Offline copy outside steamapps. UE4SS 4.0 required.");
                    if ui.button("Choose ue4ss folder…").clicked(){
                        if let Some(p)=rfd::FileDialog::new().pick_folder(){self.mod_root=Some(p);self.consent=false;self.remove_confirm=false;}
                    }
                    if let Some(root)=self.mod_root.clone(){
                        ui.label(root.display().to_string());
                        ui.horizontal(|ui|{
                            if ui.button("Install offline mod").clicked(){
                                let msg=match super::offline::install(&root){Ok(())=>"Mod ready. Start sync before launching Play Offline.".into(),Err(e)=>format!("Install failed: {e}")};
                                self.line(msg);
                            }
                            if ui.button(if self.remove_confirm{"Confirm removal of mod and journals"}else{"Remove mod…"}).clicked(){
                                if self.remove_confirm{
                                    let msg=match super::offline::remove(&root){Ok(())=>"Mod removed.".into(),Err(e)=>format!("Removal stopped: {e}")};
                                    self.line(msg);self.consent=false;
                                }
                                self.remove_confirm=!self.remove_confirm;
                            }
                            if self.remove_confirm&&ui.button("Cancel").clicked(){self.remove_confirm=false;}
                        });
                        ui.checkbox(&mut self.consent,"Send matched scores, task IDs, names, modes and times to 143");
                    }
                });
            }else{
            ui.label("Aimbeast history location");
            if self.scanning.is_some(){ui.label("Looking for Aimbeast in Steam libraries…");}
            ui.add_enabled_ui(!active&&self.scanning.is_none(),|ui|{
                ui.horizontal(|ui|{
                    if ui.button("Find Aimbeast").clicked(){self.find_folders(None);}
                    if ui.button("Choose Steam or Aimbeast folder…").clicked(){
                        if let Some(p)=rfd::FileDialog::new().pick_folder(){self.find_folders(Some(p));}
                    }
                });
                if self.candidates.len()>1{
                    let select_label=self.folder.as_ref().map(|p|p.display().to_string())
                        .unwrap_or_else(||"Select the installation you use".into());
                    egui::ComboBox::from_id_salt("normal_history_folder")
                        .width(ui.available_width().min(520.0))
                        .selected_text(select_label)
                        .show_ui(ui,|ui|{
                            for path in &self.candidates{
                                if ui.selectable_label(self.folder.as_ref()==Some(path),path.display().to_string()).clicked(){
                                    self.folder=Some(path.clone());self.consent=false;
                                }
                            }
                        });
                }
                if let Some(folder)=&self.folder{ui.label(folder.display().to_string());}
                ui.label("Only server-listed files for your active fights are sent to the selected 143 endpoint from Normal and the optional Ranked folder beside it.");
                ui.add_enabled(self.folder.is_some(),egui::Checkbox::new(&mut self.consent,"Allow synchronization from Normal and its Ranked sibling"));
            });
            }
            let selected=if self.offline{self.mod_root.is_some()}else{self.folder.is_some()};
            ui.horizontal(|ui|{
                if ui.add_enabled(!active&&self.token.is_some()&&selected&&self.consent,egui::Button::new("START SYNC")).clicked(){self.start();}
                if ui.add_enabled(self.syncing&&!self.stopping,egui::Button::new("STOP")).clicked(){self.stop.store(true,Ordering::Relaxed);self.stopping=true;}
                #[cfg(any(windows,target_os="linux"))]
                if self.tray.is_some()&&ui.button("Minimize").clicked(){ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));}
                if ui.button("Clear log").clicked(){self.log.clear();}
            });
            ui.separator();ui.label(egui::RichText::new("SESSION LOG").small().strong());
            egui::ScrollArea::vertical().id_salt("log").max_height(164.0).stick_to_bottom(true).auto_shrink([false,false]).show(ui,|ui|{for s in &self.log{ui.label(egui::RichText::new(s).monospace().size(12.0));}});
            });
        });
    }
}
pub fn launch()->eframe::Result<()>{
    let options=eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([660.0,740.0]).with_min_inner_size([530.0,540.0]),..Default::default()};
    eframe::run_native("143 Octagon Sync",options,Box::new(|cc|{
        let mut v=egui::Visuals::dark();v.panel_fill=egui::Color32::from_rgb(20,19,23);v.selection.bg_fill=egui::Color32::from_rgb(106,84,48);cc.egui_ctx.set_visuals(v);
        let mut app=App::default();
        #[cfg(any(windows,target_os="linux"))]
        match tray::Tray::new(&cc.egui_ctx,app.stop.clone()){
            Ok(t)=>app.tray=Some(t),Err(_)=>app.line("Notification area unavailable; normal window mode.".into()),
        }
        app.find_folders(None);app.connect(true);Ok(Box::new(app))
    }))
}
