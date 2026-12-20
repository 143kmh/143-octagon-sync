//! Linux tray via the session D-Bus StatusNotifierItem protocol.
use eframe::egui;
use ksni::{blocking::{Handle,TrayMethods},menu::StandardItem};
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};

struct Item {
    ctx:egui::Context, stop:Arc<AtomicBool>, show:Arc<AtomicBool>, quit:Arc<AtomicBool>
}
impl Item {
    fn open(&self){self.show.store(true,Ordering::Relaxed);self.ctx.request_repaint();}
}
impl ksni::Tray for Item {
    fn id(&self)->String{"143-octagon-sync".into()}
    fn title(&self)->String{"143 Octagon Sync".into()}
    fn icon_pixmap(&self)->Vec<ksni::Icon>{
        let mut data=Vec::with_capacity(32*32*4);
        for y in 0i32..32 {for x in 0i32..32{
            let a=(x-15).abs();let b=(y-15).abs();
            let outer=a<=12&&b<=12&&a+b<=18;
            let inner=a<=9&&b<=9&&a+b<=13;
            data.extend_from_slice(if outer&&!inner||a+b<4{&[255,199,173,223]}else if inner{&[255,49,42,61]}else{&[0,0,0,0]});
        }}
        vec![ksni::Icon{width:32,height:32,data}]
    }
    fn activate(&mut self,_x:i32,_y:i32){self.open();}
    fn menu(&self)->Vec<ksni::MenuItem<Self>>{
        vec![
            StandardItem{label:"Open Octagon Sync".into(),activate:Box::new(|t:&mut Self|t.open()),..Default::default()}.into(),
            StandardItem{label:"Stop synchronization".into(),activate:Box::new(|t:&mut Self|{t.stop.store(true,Ordering::Relaxed);t.open();}),..Default::default()}.into(),
            StandardItem{label:"Quit".into(),activate:Box::new(|t:&mut Self|{t.stop.store(true,Ordering::Relaxed);t.quit.store(true,Ordering::Relaxed);t.ctx.request_repaint();}),..Default::default()}.into(),
        ]
    }
}
pub struct Tray{_handle:Handle<Item>,pub show:Arc<AtomicBool>,pub quit:Arc<AtomicBool>}
impl Tray{
    pub fn new(ctx:&egui::Context,stop:Arc<AtomicBool>)->Result<Self,Box<dyn std::error::Error>>{
        let show=Arc::new(AtomicBool::new(false));let quit=Arc::new(AtomicBool::new(false));
        let handle=Item{ctx:ctx.clone(),stop,show:show.clone(),quit:quit.clone()}.spawn()?;
        Ok(Self{_handle:handle,show,quit})
    }
}
