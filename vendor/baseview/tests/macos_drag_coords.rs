#[cfg(target_os = "macos")]
fn main() {
    use baseview::{
        DropEffect, Event, EventStatus, MouseEvent, Point, Size, Window, WindowHandler,
        WindowOpenOptions, WindowScalePolicy,
    };
    use cocoa::appkit::{NSBackingStoreBuffered, NSView, NSWindow, NSWindowStyleMask};
    use cocoa::base::{id, nil, BOOL, YES};
    use cocoa::foundation::{NSAutoreleasePool, NSPoint, NSRect, NSSize, NSUInteger};
    use objc::declare::ClassDecl;
    use objc::runtime::{Class, Object, Sel};
    use objc::{class, msg_send, sel, sel_impl};
    use raw_window_handle::{AppKitWindowHandle, HasRawWindowHandle, RawWindowHandle};
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex, Once};
    use uuid::Uuid;

    struct RawParent(id);
    unsafe impl HasRawWindowHandle for RawParent {
        fn raw_window_handle(&self) -> RawWindowHandle {
            let mut handle = AppKitWindowHandle::empty();
            handle.ns_view = self.0 as *mut c_void;
            RawWindowHandle::AppKit(handle)
        }
    }

    struct CaptureHandler(Arc<Mutex<Vec<(&'static str, Point)>>>);
    impl WindowHandler for CaptureHandler {
        fn on_frame(&mut self, _window: &mut Window) {}
        fn on_event(&mut self, _window: &mut Window, event: Event) -> EventStatus {
            match event {
                Event::Mouse(MouseEvent::DragEntered { position, .. }) => {
                    self.0.lock().unwrap().push(("entered", position));
                    EventStatus::AcceptDrop(DropEffect::Copy)
                }
                Event::Mouse(MouseEvent::DragMoved { position, .. }) => {
                    self.0.lock().unwrap().push(("moved", position));
                    EventStatus::AcceptDrop(DropEffect::Copy)
                }
                Event::Mouse(MouseEvent::DragDropped { position, .. }) => {
                    self.0.lock().unwrap().push(("dropped", position));
                    EventStatus::AcceptDrop(DropEffect::Copy)
                }
                _ => EventStatus::Ignored,
            }
        }
    }

    extern "C" fn property_yes(_this: &Object, _sel: Sel) -> BOOL {
        YES
    }

    fn drag_info_class() -> &'static Class {
        static INIT: Once = Once::new();
        static mut CLS: Option<&'static Class> = None;
        extern "C" fn dragging_location(this: &Object, _sel: Sel) -> NSPoint {
            unsafe { NSPoint::new(*this.get_ivar::<f64>("x"), *this.get_ivar::<f64>("y")) }
        }
        extern "C" fn dragging_pasteboard(_this: &Object, _sel: Sel) -> id {
            unsafe { msg_send![class!(NSPasteboard), pasteboardWithUniqueName] }
        }
        unsafe {
            INIT.call_once(|| {
                let mut decl = ClassDecl::new("BaseviewTestDragInfo", class!(NSObject)).unwrap();
                decl.add_ivar::<f64>("x");
                decl.add_ivar::<f64>("y");
                decl.add_method(
                    sel!(draggingLocation),
                    dragging_location as extern "C" fn(&Object, Sel) -> NSPoint,
                );
                decl.add_method(
                    sel!(draggingPasteboard),
                    dragging_pasteboard as extern "C" fn(&Object, Sel) -> id,
                );
                CLS = Some(decl.register());
            });
            CLS.unwrap()
        }
    }

    unsafe fn check_drag_coords(
        label: &str,
        window_size: (f64, f64),
        view_frame: (f64, f64, f64, f64),
        window_point: (f64, f64),
        expected_view_point: (f64, f64),
        flip_parent: bool,
    ) {
        let pool = NSAutoreleasePool::new(nil);
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(window_size.0, window_size.1));
        let window = NSWindow::alloc(nil).initWithContentRect_styleMask_backing_defer_(
            rect,
            NSWindowStyleMask::NSBorderlessWindowMask,
            NSBackingStoreBuffered,
            YES,
        );
        let content: id = window.contentView();
        let parent: id = if flip_parent {
            let class_name = format!("BaseviewTestFlippedParent_{}", Uuid::new_v4().to_simple());
            let mut decl = ClassDecl::new(&class_name, class!(NSView)).unwrap();
            decl.add_method(sel!(isFlipped), property_yes as extern "C" fn(&Object, Sel) -> BOOL);
            let cls = decl.register();
            let v: id = msg_send![cls, alloc];
            v.initWithFrame_(rect);
            let _: () = msg_send![content, addSubview: v];
            v
        } else {
            content
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&events);
        let mut handle = Window::open_parented(
            &RawParent(parent),
            WindowOpenOptions {
                title: String::new(),
                size: Size::new(view_frame.2, view_frame.3),
                scale: WindowScalePolicy::ScaleFactor(1.0),
                #[cfg(feature = "opengl")]
                gl_config: None,
            },
            move |_window| CaptureHandler(captured),
        );
        let RawWindowHandle::AppKit(raw) = handle.raw_window_handle() else {
            panic!("expected AppKit window handle");
        };
        let view = raw.ns_view as id;
        let frame = NSRect::new(
            NSPoint::new(view_frame.0, view_frame.1),
            NSSize::new(view_frame.2, view_frame.3),
        );
        let _: () = msg_send![view, setFrame: frame];
        let sender: id = msg_send![drag_info_class(), new];
        (*sender).set_ivar("x", window_point.0);
        (*sender).set_ivar("y", window_point.1);

        let _: NSUInteger = msg_send![view, draggingEntered: sender];
        let _: NSUInteger = msg_send![view, draggingUpdated: sender];
        let _: BOOL = msg_send![view, performDragOperation: sender];

        let got = events.lock().unwrap().clone();
        let expected = Point::new(expected_view_point.0, expected_view_point.1);
        assert_eq!(
            got,
            vec![("entered", expected), ("moved", expected), ("dropped", expected)],
            "{label}"
        );

        let () = msg_send![sender, release];
        handle.close();
        let flipped_cls: Option<*mut Class> = if flip_parent {
            let _: () = msg_send![parent, removeFromSuperview];
            let cls: *const Class = msg_send![parent, class];
            let () = msg_send![parent, release];
            Some(cls as *mut Class)
        } else {
            None
        };
        let () = msg_send![window, release];
        let () = msg_send![pool, drain];
        if let Some(cls) = flipped_cls {
            objc::runtime::objc_disposeClassPair(cls);
        }
    }

    unsafe {
        // Detached view filling an 800x600 window: 50 pt from the bottom is y = 550 in a flipped view.
        check_drag_coords(
            "detached 800x600 view",
            (800.0, 600.0),
            (0.0, 0.0, 800.0, 600.0),
            (100.0, 50.0),
            (100.0, 550.0),
            false,
        );
        // Docked view offset inside a larger unflipped host window (y=20..620 from bottom).
        check_drag_coords(
            "docked in unflipped host view",
            (1000.0, 800.0),
            (40.0, 20.0, 800.0, 600.0),
            (140.0, 70.0),
            (100.0, 550.0),
            false,
        );
        // Docked view inside a flipped host container (y=120..720 from top => 80..680 from bottom).
        check_drag_coords(
            "docked in flipped host view",
            (1000.0, 800.0),
            (40.0, 120.0, 800.0, 600.0),
            (140.0, 130.0),
            (100.0, 550.0),
            true,
        );
    }
    println!("macos_drag_coords: ok");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
