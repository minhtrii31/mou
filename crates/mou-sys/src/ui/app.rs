//! The application object: starting, quitting, and news from the system.

use super::{mtm, ns};
use crate::guard::guard;
use block2::RcBlock;
use mou_core::text::Lang;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationDidChangeScreenParametersNotification, NSApplicationTerminateReply, NSWorkspace,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidLaunchApplicationNotification,
    NSWorkspaceDidTerminateApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSNotificationName, NSObject,
    NSObjectProtocol, NSURL,
};
use std::ptr::NonNull;

/// News from the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Started,
    /// The user opened the app again, for example from Finder.
    Reopened,
    /// Last chance to clean up.
    Quitting,
    WillSleep,
    DidWake,
    /// Another user's session is on screen, or this one is back.
    SessionInactive,
    SessionActive,
    FrontAppChanged,
    /// Some app started or quit.
    AppsChanged,
    ScreensChanged,
    KeyboardLayoutChanged,
    ScrollDirectionChanged,
    AccessibilityChanged,
}

type Handler = Box<dyn Fn(Event)>;

struct Ivars {
    handler: Handler,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouAppDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_launch(&self, _: &NSNotification) {
            self.tell(Event::Started);
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _: &NSApplication, _: bool) -> bool {
            self.tell(Event::Reopened);
            false
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            self.tell(Event::Quitting);
            NSApplicationTerminateReply::TerminateNow
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn after_last_window(&self, _: &NSApplication) -> bool {
            false
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn secure_state(&self, _: &NSApplication) -> bool {
            true
        }
    }
);

impl Delegate {
    fn tell(&self, e: Event) {
        guard((), || (self.ivars().handler)(e));
    }
}

/// Keeps the observers alive.
struct App {
    delegate: Retained<Delegate>,
}

/// Runs the app until it quits. `handler` gets all news, starting with [`Event::Started`].
pub fn run(handler: impl Fn(Event) + 'static) {
    let app = NSApplication::sharedApplication(mtm());
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let d = Delegate::alloc(mtm()).set_ivars(Ivars { handler: Box::new(handler) });
    // SAFETY: NSObject's `init` has this signature.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(d), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let a = App { delegate };
    a.observe();
    app.run();
}

impl App {
    fn observe(&self) {
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        let normal = NSNotificationCenter::defaultCenter();
        let distributed = NSDistributedNotificationCenter::defaultCenter();
        let add = |center: &NSNotificationCenter, name: &NSNotificationName, e: Event| {
            let d = self.delegate.clone();
            let block = RcBlock::new(move |_: NonNull<NSNotification>| d.tell(e));
            // SAFETY: without a queue the block runs on the posting thread, which is the main thread for all
            // of these. The observer is never removed, because it is needed until the end.
            let token =
                unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
            std::mem::forget(token);
        };
        // SAFETY: reads constants of the framework.
        unsafe {
            for (name, e) in [
                (NSWorkspaceWillSleepNotification, Event::WillSleep),
                (NSWorkspaceDidWakeNotification, Event::DidWake),
                (NSWorkspaceSessionDidResignActiveNotification, Event::SessionInactive),
                (NSWorkspaceSessionDidBecomeActiveNotification, Event::SessionActive),
                (NSWorkspaceDidActivateApplicationNotification, Event::FrontAppChanged),
                (NSWorkspaceDidLaunchApplicationNotification, Event::AppsChanged),
                (NSWorkspaceDidTerminateApplicationNotification, Event::AppsChanged),
            ] {
                add(&workspace, name, e);
            }
            add(&normal, NSApplicationDidChangeScreenParametersNotification, Event::ScreensChanged);
        }
        for (name, e) in [
            ("com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged", Event::KeyboardLayoutChanged),
            ("SwipeScrollDirectionDidChangeNotification", Event::ScrollDirectionChanged),
            ("com.apple.accessibility.api", Event::AccessibilityChanged),
        ] {
            add(&distributed, &ns(name), e);
        }
    }
}

/// The first of the user's languages that mou speaks. macOS can also have one for this app alone.
pub fn system_language() -> Lang {
    let list = objc2_foundation::NSLocale::preferredLanguages();
    list.iter().find_map(|l| spoken(&l.to_string())).unwrap_or(Lang::English)
}

/// The language of System Settings and the rest of macOS, without a choice for this app alone.
pub fn macos_language() -> Lang {
    let all = objc2_foundation::NSUserDefaults::standardUserDefaults();
    let list = all
        .persistentDomainForName(&ns("NSGlobalDomain"))
        .and_then(|d| d.objectForKey(&ns("AppleLanguages")))
        .and_then(|l| l.downcast::<objc2_foundation::NSArray>().ok());
    // macOS speaks its first language, and mou only knows the names in two.
    let first =
        list.and_then(|l| l.firstObject()).and_then(|l| l.downcast::<objc2_foundation::NSString>().ok());
    first.and_then(|l| spoken(&l.to_string())).unwrap_or(Lang::English)
}

fn spoken(code: &str) -> Option<Lang> {
    match code.get(..2) {
        Some("vi") => Some(Lang::Vietnamese),
        Some("en") => Some(Lang::English),
        _ => None,
    }
}

const fn code(name: [u8; 4]) -> u32 {
    u32::from_be_bytes(name)
}

/// Whether macOS has opened the app because the user logged in, and not the user. Only right while the app starts.
pub fn opened_at_login() -> bool {
    use objc2_foundation::NSAppleEventManager;
    const OPEN: u32 = code(*b"oapp");
    const PROPERTY: u32 = code(*b"prdt");
    const LOGIN_ITEM: u32 = code(*b"lgit");
    let said = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent().is_some_and(|e| {
        // SAFETY: both methods have these signatures; the codes are 32 bits wide.
        let (id, why): (u32, Option<Retained<objc2_foundation::NSAppleEventDescriptor>>) =
            unsafe { (msg_send![&*e, eventID], msg_send![&*e, paramDescriptorForKeyword: PROPERTY]) };
        id == OPEN && why.is_some_and(|d| d.enumCodeValue() == LOGIN_ITEM)
    });
    // The Dock starts with the session. Right after it, nobody has opened anything by hand yet.
    said || {
        let dock = objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(&ns(
            "com.apple.dock",
        ));
        dock.firstObject().and_then(|d| d.launchDate()).is_some_and(|d| -d.timeIntervalSinceNow() < 45.0)
    }
}

/// Runs a closure on the main thread, soon. Can be called from every thread.
pub fn on_main(f: impl FnOnce() + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || guard((), f));
}

/// Brings mou and its windows to the front, in the order they have.
pub fn activate() {
    NSApplication::sharedApplication(mtm()).activate();
}

pub fn quit() {
    NSApplication::sharedApplication(mtm()).terminate(None::<&AnyObject>);
}

/// Opens a page of System Settings or a file in its app.
pub fn open_url(url: &str) -> bool {
    NSURL::URLWithString(&ns(url)).is_some_and(|u| NSWorkspace::sharedWorkspace().openURL(&u))
}

/// Shows a file in Finder.
pub fn reveal(path: &std::path::Path) {
    let u = NSURL::fileURLWithPath(&ns(&path.to_string_lossy()));
    NSWorkspace::sharedWorkspace()
        .activateFileViewerSelectingURLs(&objc2_foundation::NSArray::from_retained_slice(&[u]));
}

pub fn animation_allowed() -> bool {
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() && !super::pretends("still")
}

/// The user wants colors that stand out from each other.
pub fn strong_contrast() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast() || super::pretends("strong")
}
