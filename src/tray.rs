//! Windows-only notification area. No auto-start, hooks, or hidden persistence.
use eframe::egui;
use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
use tray_icon::{Icon,TrayIcon,TrayIconBuilder,menu::{Menu,MenuItem,MenuEvent}};

pub struct Tray { _icon:TrayIcon, pub show:Arc<AtomicBool>, pub quit:Arc<AtomicBool> }
impl Tray {
    pub fn new(ctx:&egui::Context, stop:Arc<AtomicBool>)->Result<Self,Box<dyn std::error::Error>>{
        let menu=Menu::new();
        let open=MenuItem::new("Open Octagon Sync",true,None);
        let pause=MenuItem::new("Stop synchronization",true,None);
        let exit=MenuItem::new("Quit",true,None);
        menu.append_items(&[&open,&pause,&exit])?;
        let open_id=open.id().clone();let pause_id=pause.id().clone();let exit_id=exit.id().clone();
        let show=Arc::new(AtomicBool::new(false));let quit=Arc::new(AtomicBool::new(false));
        // Small engraved lilac octagon, generated locally without image files.
        let mut rgba=Vec::with_capacity(32*32*4);
        for y in 0i32..32 {for x in 0i32..32{
            let a=(x-15).abs();let b=(y-15).abs();
            let outer=a<=12&&b<=12&&a+b<=18;let inner=a<=9&&b<=9&&a+b<=13;
            rgba.extend_from_slice(if outer&&!inner||a+b<4{&[199,173,223,255]}else if inner{&[49,42,61,255]}else{&[0,0,0,0]});
        }}
        let icon=Icon::from_rgba(rgba,32,32)?;
        let tray=TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("143 Octagon Sync").with_icon(icon).build()?;
        let ctx=ctx.clone();let show_flag=show.clone();let quit_flag=quit.clone();
        MenuEvent::set_event_handler(Some(move|e:MenuEvent|{
            if e.id==open_id{show_flag.store(true,Ordering::Relaxed);}
            else if e.id==pause_id{stop.store(true,Ordering::Relaxed);show_flag.store(true,Ordering::Relaxed);}
            else if e.id==exit_id{stop.store(true,Ordering::Relaxed);quit_flag.store(true,Ordering::Relaxed);}
            ctx.request_repaint();
        }));
        Ok(Self{_icon:tray,show,quit})
    }
}
