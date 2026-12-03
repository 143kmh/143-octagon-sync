//! UI only. File access and HTTPS are delegated to the same worker as CLI.
use super::{normal_folder, valid_match, valid_token, watch_loop};
use cap_std::{ambient_authority, fs::Dir};
use eframe::egui;
use std::{collections::VecDeque, path::Path, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread, time::Duration};

enum Event { Line(String), Finished }
struct App {
    folder: String,
    match_id: String,
    token: String,
    consent: bool,
    log: VecDeque<String>,
    receiver: Option<mpsc::Receiver<Event>>,
    stop: Arc<AtomicBool>,
    stopping: bool,
}
impl Default for App {
    fn default() -> Self {
        Self { folder:String::new(), match_id:String::new(), token:String::new(),
            consent:false, log:VecDeque::new(), receiver:None,
            stop:Arc::new(AtomicBool::new(false)), stopping:false }
    }
}
impl App {
    fn line(&mut self, text: String) {
        if self.log.len() >= 200 { self.log.pop_front(); }
        self.log.push_back(text);
    }
    fn start(&mut self) {
        if self.receiver.is_some() || !self.consent { return; }
        if !normal_folder(Path::new(self.folder.trim())) || !valid_match(self.match_id.trim()) || !valid_token(self.token.trim()) {
            self.line("Check folder, Match ID and token.".into()); return;
        }
        let dir = match Dir::open_ambient_dir(self.folder.trim(), ambient_authority()) {
            Ok(dir)=>dir, Err(_)=>{self.line("Cannot open selected directory.".into());return;}
        };
        let match_id = self.match_id.trim().to_owned();
        let token = std::mem::take(&mut self.token);
        let (tx, rx) = mpsc::channel();
        self.stop = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&self.stop);
        self.receiver = Some(rx);
        self.stopping = false;
        self.line("Session started. Waiting for server manifest.".into());
        thread::spawn(move || {
            let result = watch_loop(&dir, &match_id, token.trim(), &stop, |line| { let _ = tx.send(Event::Line(line)); });
            if let Err(e) = result { let _ = tx.send(Event::Line(format!("Stopped: {e}"))); }
            let _ = tx.send(Event::Finished);
        });
    }
    fn drain(&mut self) {
        let mut done = false;
        let mut lines = Vec::new();
        if let Some(rx) = &self.receiver {
            loop {
                match rx.try_recv() {
                    Ok(Event::Line(s))=>lines.push(s),
                    Ok(Event::Finished)=>{done=true;break;}
                    Err(mpsc::TryRecvError::Empty)=>break,
                    Err(mpsc::TryRecvError::Disconnected)=>{done=true;break;}
                }
            }
        }
        for s in lines {self.line(s);}
        if done {
            self.receiver=None;self.stopping=false;
            self.consent=false;
            self.line("Session ended. No further uploads.".into());
        }
    }
}
impl Drop for App {
    fn drop(&mut self) {self.stop.store(true,Ordering::Relaxed);}
}
impl eframe::App for App {
    fn update(&mut self, ctx:&egui::Context, _: &mut eframe::Frame) {
        self.drain();
        let active=self.receiver.is_some();
        if active {ctx.request_repaint_after(Duration::from_millis(250));}
        egui::CentralPanel::default().show(ctx,|ui|{
            ui.horizontal(|ui|{
                ui.heading(egui::RichText::new("143 OCTAGON").color(egui::Color32::from_rgb(207,174,105)).strong().size(23.0));
                ui.label(egui::RichText::new("SYNC / PREVIEW").small().weak());
            });
            ui.add_space(4.0);
            ui.label(if self.stopping {"STOPPING · waiting for current request"} else if active {"RUNNING · session active"} else {"OFFLINE · no uploads"});
            ui.separator();
            ui.add_enabled_ui(!active, |ui|{
                ui.label("Aimbeast / Trainer / Statistics / Normal");
                ui.horizontal(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width((ui.available_width()-84.0).max(120.0)).hint_text("Paste folder path"));
                    if ui.button("Browse…").clicked() {
                        if let Some(path)=rfd::FileDialog::new().pick_folder(){
                            self.folder=path.to_string_lossy().into_owned();self.consent=false;
                        }
                    }
                });
                ui.label("Match ID");
                ui.add(egui::TextEdit::singleline(&mut self.match_id).desired_width(f32::INFINITY));
                ui.label("Upload token (from My Fight)");
                ui.add(egui::TextEdit::singleline(&mut self.token).password(true).desired_width(f32::INFINITY));
                ui.add_space(5.0);
                ui.label("Only server-listed Normal scenario files. Entire changed histories are sent to 143aim.club. First snapshot is a baseline. No telemetry or game access.");
                ui.checkbox(&mut self.consent,"I authorize uploads of matching history files from this folder.");
            });
            ui.horizontal(|ui|{
                if ui.add_enabled(!active&&self.consent,egui::Button::new("START SYNC")).clicked(){self.start();}
                if ui.add_enabled(active&&!self.stopping,egui::Button::new("STOP")).clicked(){
                    self.stop.store(true,Ordering::Relaxed);self.stopping=true;
                    self.line("Stop requested; current request may finish.".into());
                }
                if ui.button("Clear log").clicked(){self.log.clear();}
            });
            ui.separator();
            ui.label(egui::RichText::new("SESSION LOG").small().strong());
            egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false,false]).show(ui,|ui|{
                for s in &self.log {ui.label(egui::RichText::new(s).monospace().size(12.0));}
            });
        });
    }
}
pub fn launch()->eframe::Result<()> {
    let options=eframe::NativeOptions {
        viewport:egui::ViewportBuilder::default().with_inner_size([590.0,500.0]).with_min_inner_size([450.0,410.0]),
        ..Default::default()
    };
    eframe::run_native("143 Octagon Sync",options,Box::new(|cc|{
        let mut v=egui::Visuals::dark();
        v.panel_fill=egui::Color32::from_rgb(20,19,23);
        v.selection.bg_fill=egui::Color32::from_rgb(106,84,48);
        cc.egui_ctx.set_visuals(v);
        Ok(Box::new(App::default()))
    }))
}
