use std::path::PathBuf;

use iced::futures::channel::mpsc::UnboundedReceiver;

#[derive(Debug, Clone)]
pub enum Event {
    Over {
        surface: usize,
        x: f32,
        y: f32,
    },
    Left,
    Dropped {
        surface: usize,
        x: f32,
        y: f32,
        paths: Vec<PathBuf>,
        copy: bool,
        mv: bool,
    },
}

#[cfg(all(unix, not(target_os = "macos")))]
pub use wayland::{Dnd, handles};

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub use other::{Dnd, handles};

#[cfg(not(all(unix, not(target_os = "macos"))))]
mod other {
    use super::*;
    use std::path::Path;

    pub struct Dnd;

    impl Dnd {
        pub fn new(_display: usize) -> Option<(Self, UnboundedReceiver<Event>)> {
            None
        }
        pub fn drag(&self, _: usize, _: &[impl AsRef<Path>], _: bool, _: bool) -> bool {
            false
        }
        pub fn stop(&mut self) {}
    }

    pub fn handles(_: &dyn iced::window::Window) -> Option<(usize, usize)> {
        None
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod wayland {
    use super::*;
    use std::ffi::OsString;
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
    use iced::window::raw_window_handle::{RawDisplayHandle, RawWindowHandle};
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use wayland_client::backend::{Backend, ObjectId};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
    use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
    use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
    use wayland_client::protocol::wl_data_source::{self, WlDataSource};
    use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
    use wayland_client::protocol::wl_pointer::{self, WlPointer};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::{self, WlSeat};
    use wayland_client::protocol::wl_surface::WlSurface;
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    };

    const URIS: &str = "text/uri-list";
    const KEYS: &str = "application/x-quay-keys";
    const BTN_LEFT: u32 = 0x110;

    struct Handles {
        manager: WlDataDeviceManager,
        device: WlDataDevice,
        qh: QueueHandle<State>,
    }

    #[derive(Default)]
    struct Shared {
        handles: OnceLock<Handles>,
        press: AtomicU32,
        stop: AtomicBool,
    }

    pub struct Dnd {
        conn: Connection,
        shared: Arc<Shared>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    pub fn handles(w: &dyn iced::window::Window) -> Option<(usize, usize)> {
        let RawDisplayHandle::Wayland(d) = w.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(s) = w.window_handle().ok()?.as_raw() else {
            return None;
        };
        Some((d.display.as_ptr() as usize, s.surface.as_ptr() as usize))
    }

    impl Dnd {
        pub fn new(display: usize) -> Option<(Self, UnboundedReceiver<Event>)> {
            let backend = unsafe { Backend::from_foreign_display(display as *mut _) };
            let conn = Connection::from_backend(backend);
            let shared = Arc::new(Shared::default());
            let (tx, rx) = unbounded();
            let (c, s) = (conn.clone(), shared.clone());
            let thread = std::thread::Builder::new()
                .name("quay-dnd".into())
                .spawn(move || run(c, s, tx))
                .ok()?;
            let dnd = Dnd {
                conn,
                shared,
                thread: Some(thread),
            };
            Some((dnd, rx))
        }

        pub fn drag(
            &self,
            surface: usize,
            paths: &[impl AsRef<Path>],
            copy: bool,
            mv: bool,
        ) -> bool {
            let Some(h) = self.shared.handles.get() else {
                return false;
            };
            let serial = self.shared.press.load(Ordering::Relaxed);
            let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface as *mut _) };
            let Ok(origin) = id.and_then(|id| WlSurface::from_id(&self.conn, id)) else {
                return false;
            };
            let list: String = paths.iter().map(|p| uri(p.as_ref())).collect();
            let source = h.manager.create_data_source(&h.qh, list);
            source.offer(URIS.into());
            source.offer(KEYS.into());
            source.set_actions(match (copy, mv) {
                (true, _) => DndAction::Copy,
                (_, true) => DndAction::Move,
                _ => DndAction::Copy | DndAction::Move,
            });
            h.device.start_drag(Some(&source), &origin, None, serial);
            self.conn.flush().is_ok()
        }

        pub fn stop(&mut self) {
            self.shared.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    #[derive(Default)]
    struct Offer {
        uris: bool,
        keys: bool,
        source_copy: bool,
        source_move: bool,
        action: bool,
    }

    type OfferData = Mutex<Offer>;

    struct Over {
        offer: WlDataOffer,
        surface: usize,
        x: f32,
        y: f32,
    }

    struct State {
        shared: Arc<Shared>,
        tx: UnboundedSender<Event>,
        pointer: Option<WlPointer>,
        keyboard: Option<WlKeyboard>,
        over: Option<Over>,
        ctrl: bool,
        shift: bool,
    }

    fn run(conn: Connection, shared: Arc<Shared>, tx: UnboundedSender<Event>) {
        let Ok((globals, mut queue)) = registry_queue_init::<State>(&conn) else {
            return;
        };
        let qh = queue.handle();
        let Ok(seat) = globals.bind::<WlSeat, _, _>(&qh, 1..=5, ()) else {
            return;
        };
        let Ok(manager) = globals.bind::<WlDataDeviceManager, _, _>(&qh, 3..=3, ()) else {
            return;
        };
        let device = manager.get_data_device(&seat, &qh, ());
        let _ = shared.handles.set(Handles {
            manager,
            device,
            qh,
        });
        let mut state = State {
            shared: shared.clone(),
            tx,
            pointer: None,
            keyboard: None,
            over: None,
            ctrl: false,
            shift: false,
        };
        let wait = Timespec {
            tv_sec: 0,
            tv_nsec: 100_000_000,
        };
        while !shared.stop.load(Ordering::Relaxed) {
            if queue.dispatch_pending(&mut state).is_err() || conn.flush().is_err() {
                break;
            }
            let Some(guard) = queue.prepare_read() else {
                continue;
            };
            let fd = guard.connection_fd();
            let ready = poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&wait));
            if ready.is_ok_and(|n| n > 0) {
                let _ = guard.read();
            }
        }
    }

    fn uri(p: &Path) -> String {
        let mut out = String::from("file://");
        for &b in p.as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out.push_str("\r\n");
        out
    }

    fn path(uri: &str) -> Option<PathBuf> {
        let rest = uri.trim_end().strip_prefix("file://")?;
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        if !rest.starts_with('/') {
            return None;
        }
        let mut out = Vec::with_capacity(rest.len());
        let mut bytes = rest.bytes();
        while let Some(b) = bytes.next() {
            if b == b'%' {
                let hex = [bytes.next()?, bytes.next()?];
                out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
            } else {
                out.push(b);
            }
        }
        Some(PathBuf::from(OsString::from_vec(out)))
    }

    impl State {
        fn leave(&mut self) {
            if let Some(o) = self.over.take() {
                o.offer.destroy();
                let _ = self.tx.unbounded_send(Event::Left);
            }
        }

        fn over(&self) {
            if let Some(o) = &self.over {
                let _ = self.tx.unbounded_send(Event::Over {
                    surface: o.surface,
                    x: o.x,
                    y: o.y,
                });
            }
        }

        fn dropped(&mut self, conn: &Connection) {
            let Some(o) = self.over.take() else {
                return;
            };
            let Some(data) = o.offer.data::<OfferData>() else {
                return;
            };
            let (uris, keys, source_copy, source_move, action) = {
                let d = data.lock().unwrap();
                (d.uris, d.keys, d.source_copy, d.source_move, d.action)
            };
            let receive = |mime: &str| {
                let (read, write) = std::io::pipe().ok()?;
                o.offer.receive(mime.into(), write.as_fd());
                Some(read)
            };
            let list = uris.then(|| receive(URIS)).flatten();
            let held = keys.then(|| receive(KEYS)).flatten();
            let _ = conn.flush();
            let (conn, tx, ctrl, shift) = (conn.clone(), self.tx.clone(), self.ctrl, self.shift);
            std::thread::spawn(move || {
                let slurp = |pipe: Option<std::io::PipeReader>| {
                    let mut s = String::new();
                    pipe.and_then(|mut p| p.read_to_string(&mut s).ok());
                    s
                };
                let list = slurp(list);
                let held = slurp(held);
                if action {
                    o.offer.finish();
                }
                o.offer.destroy();
                let _ = conn.flush();
                let paths: Vec<PathBuf> = list.lines().filter_map(path).collect();
                let _ = tx.unbounded_send(if paths.is_empty() {
                    Event::Left
                } else {
                    Event::Dropped {
                        surface: o.surface,
                        x: o.x,
                        y: o.y,
                        paths,
                        copy: held == "copy" || ctrl || (!keys && !source_move),
                        mv: held == "move" || shift || (!keys && !source_copy),
                    }
                });
            });
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    delegate_noop!(State: ignore WlDataDeviceManager);

    impl Dispatch<WlSeat, ()> for State {
        fn event(
            state: &mut Self,
            seat: &WlSeat,
            event: wl_seat::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            let wl_seat::Event::Capabilities {
                capabilities: WEnum::Value(c),
            } = event
            else {
                return;
            };
            if c.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if c.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
        }
    }

    impl Dispatch<WlPointer, ()> for State {
        fn event(
            state: &mut Self,
            _: &WlPointer,
            event: wl_pointer::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_pointer::Event::Button {
                serial,
                button: BTN_LEFT,
                state: WEnum::Value(wl_pointer::ButtonState::Pressed),
                ..
            } = event
            {
                state.shared.press.store(serial, Ordering::Relaxed);
            }
        }
    }

    impl Dispatch<WlKeyboard, ()> for State {
        fn event(
            state: &mut Self,
            _: &WlKeyboard,
            event: wl_keyboard::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_keyboard::Event::Modifiers { mods_depressed, .. } = event {
                state.shift = mods_depressed & 1 != 0;
                state.ctrl = mods_depressed & 4 != 0;
            }
        }
    }

    impl Dispatch<WlDataDevice, ()> for State {
        fn event(
            state: &mut Self,
            _: &WlDataDevice,
            event: wl_data_device::Event,
            _: &(),
            conn: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_device::Event::Enter {
                    serial,
                    surface,
                    x,
                    y,
                    id: Some(offer),
                } => {
                    state.leave();
                    let Some(data) = offer.data::<OfferData>() else {
                        return;
                    };
                    let (uris, source_copy) = {
                        let d = data.lock().unwrap();
                        (d.uris, d.source_copy)
                    };
                    offer.accept(serial, uris.then(|| URIS.into()));
                    if uris {
                        let prefer = if source_copy {
                            DndAction::Copy
                        } else {
                            DndAction::Move
                        };
                        offer.set_actions(DndAction::Copy | DndAction::Move, prefer);
                    }
                    state.over = Some(Over {
                        offer,
                        surface: surface.id().as_ptr() as usize,
                        x: x as f32,
                        y: y as f32,
                    });
                    state.over();
                }
                wl_data_device::Event::Motion { x, y, .. } => {
                    if let Some(o) = &mut state.over {
                        (o.x, o.y) = (x as f32, y as f32);
                    }
                    state.over();
                }
                wl_data_device::Event::Leave => state.leave(),
                wl_data_device::Event::Drop => state.dropped(conn),
                wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
                _ => {}
            }
        }

        event_created_child!(State, WlDataDevice, [
            wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default()),
        ]);
    }

    impl Dispatch<WlDataOffer, OfferData> for State {
        fn event(
            _: &mut Self,
            _: &WlDataOffer,
            event: wl_data_offer::Event,
            data: &OfferData,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            let mut d = data.lock().unwrap();
            match event {
                wl_data_offer::Event::Offer { mime_type } => {
                    d.uris |= mime_type == URIS;
                    d.keys |= mime_type == KEYS;
                }
                wl_data_offer::Event::SourceActions {
                    source_actions: WEnum::Value(a),
                } => {
                    d.source_copy = a.contains(DndAction::Copy);
                    d.source_move = a.contains(DndAction::Move);
                }
                wl_data_offer::Event::Action {
                    dnd_action: WEnum::Value(a),
                } => d.action = !a.is_empty(),
                _ => {}
            }
        }
    }

    impl Dispatch<WlDataSource, String> for State {
        fn event(
            state: &mut Self,
            source: &WlDataSource,
            event: wl_data_source::Event,
            list: &String,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_source::Event::Send { mime_type, fd } => {
                    let text = match mime_type.as_str() {
                        URIS => list.clone(),
                        KEYS if state.ctrl => "copy".into(),
                        KEYS if state.shift => "move".into(),
                        _ => String::new(),
                    };
                    std::thread::spawn(move || {
                        let _ = std::fs::File::from(fd).write_all(text.as_bytes());
                    });
                }
                wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                    source.destroy()
                }
                _ => {}
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn uris_round_trip() {
            let p = Path::new("/tmp/a b/100%/ü#?.txt");
            assert_eq!(path(&uri(p)), Some(p.to_path_buf()));
            assert_eq!(path("file://localhost/x"), Some("/x".into()));
            assert_eq!(path("file://otherhost/x"), None);
            assert_eq!(path("http://x/y"), None);
        }
    }
}
