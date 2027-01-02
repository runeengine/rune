use cef::*;
use rune_html::{Args, origin};
use std::cell::RefCell;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Environment variable that, set to `1`, lets games draw without a graphics card, for tests and
/// virtual machines. Chromium does not do so by itself, as it makes an attack easier.
const SOFTWARE_ENV: &str = "RUNE_HTML_SOFTWARE";

const SIZE: Size = Size {
    width: 1280,
    height: 720,
};
const BLACK: u32 = 0xff00_0000;

/// Turns off what Chromium connects to for itself, of which a game has no use, and what it asks whoever
/// uses it as a browser.
///
/// Found with `--log-net-log` and CEF 154: to be looked at again with each series of CEF.
const SWITCHES: &[(&str, &str)] = &[
    ("allow-browser-signin", "false"),
    ("disable-background-networking", ""),
    ("disable-component-update", ""),
    ("disable-default-apps", ""),
    ("disable-domain-reliability", ""),
    ("disable-extensions", ""),
    ("disable-sync", ""),
    ("no-default-browser-check", ""),
    ("no-first-run", ""),
    ("no-pings", ""),
    // Asked in spite of the others, so they are looked for where nothing is.
    ("component-updater", "url-source=http://127.0.0.1:9/"),
    ("gaia-url", "http://127.0.0.1:9/"),
    // Otherwise the user may have to unlock their keyring, only to encrypt cookies.
    ("password-store", "basic"),
];

/// Goes with [`SWITCHES`].
const DISABLED_FEATURES: &[&str] = &[
    "AimEnabled",
    "AimServerEligibilityEnabled",
    "NetworkTimeServiceQuerying",
    "PreconnectToSearch",
];

// The codes of keys that Chromium uses on all systems.
const KEY_R: i32 = 0x52;
const KEY_F11: i32 = 0x7a;
const KEY_F12: i32 = 0x7b;

thread_local! {
    /// The window, on the thread that it belongs to.
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with_window(f: impl FnOnce(&Window)) {
    // Cloned, as what `f` does to the window may lead back here.
    let window = WINDOW.with_borrow(Clone::clone);
    if let Some(window) = window {
        f(&window);
    }
}

/// What all handlers know.
struct Game {
    args: Args,
    failed: AtomicBool,
}

impl Game {
    fn fail(&self, error: &str) {
        eprintln!("error: {error}");
        self.failed.store(true, Ordering::Relaxed);
        with_window(|window| window.close());
    }

    /// Says that the game wanted to go to `url`.
    fn refuse(&self, url: Option<&CefString>) {
        let url = url.map(ToString::to_string).unwrap_or_default();
        // Chromium has escaped it, so that it cannot do anything to a terminal.
        if url.starts_with("https://") || url.starts_with("http://") {
            eprintln!("The game wanted to open {url}");
        }
    }
}

pub fn main() -> ExitCode {
    // Chooses the version of the API that this is built for, before anything else is called.
    api_hash(sys::CEF_API_VERSION_LAST, 0);

    let main_args = cef::args::Args::new();
    let code = execute_process(
        Some(main_args.as_main_args()),
        Some(&mut GameApp::new(None)),
        std::ptr::null_mut(),
    );
    if code >= 0 {
        // This was one of CEF's other processes.
        return ExitCode::from(u8::try_from(code).unwrap_or(1));
    }

    match run(&main_args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Shows the game until its window is closed. Returns whether nothing went wrong.
fn run(main_args: &cef::args::Args) -> Result<bool, String> {
    let args = Args::parse(std::env::args_os().skip(1))?;
    // CEF would end without a word about it.
    if std::fs::metadata("/proc/self").is_ok_and(|process| process.uid() == 0) {
        return Err("games are not run as root, for whom there is no sandbox".into());
    }
    let store = args.store.to_str().ok_or("the store is not UTF-8")?;
    let settings = Settings {
        no_sandbox: 0,
        // Nothing but what is set here: the command line is for `Args`.
        command_line_args_disabled: 1,
        root_cache_path: store.into(),
        cache_path: store.into(),
        // As a browser that is not closed between runs.
        persist_session_cookies: 1,
        background_color: BLACK,
        // Chromium reports errors that are none, such as a desktop without one of its services. Why it
        // cannot start, above all for want of a sandbox, is fatal.
        log_severity: LogSeverity::FATAL,
        ..Default::default()
    };
    let game = Arc::new(Game {
        args,
        failed: AtomicBool::new(false),
    });
    let initialized = initialize(
        Some(main_args.as_main_args()),
        Some(&settings),
        Some(&mut GameApp::new(Some(Arc::clone(&game)))),
        std::ptr::null_mut(),
    );
    if initialized == 0 {
        return Err(format!("CEF cannot start: its code is {}", get_exit_code()));
    }
    std::thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        post_task(ThreadId::UI, Some(&mut Close::new()));
    });
    run_message_loop();
    shutdown();
    Ok(!game.failed.load(Ordering::Relaxed))
}

wrap_task! {
    struct Close;

    impl Task {
        fn execute(&self) {
            with_window(|window| window.close());
        }
    }
}

wrap_app! {
    struct GameApp {
        // Only in the main process.
        game: Option<Arc<Game>>,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let Some(command_line) = command_line else {
                return;
            };
            if process_type.is_some_and(|name| !name.to_string().is_empty()) {
                return;
            }
            let set = |name: &str, value: &str| {
                let (name, value) = (CefString::from(name), CefString::from(value));
                command_line.append_switch_with_value(Some(&name), Some(&value));
            };
            for (name, value) in SWITCHES {
                set(name, value);
            }
            // CEF turns some off itself, and does not work with them.
            let name = CefString::from("disable-features");
            let by_cef = CefString::from(&command_line.switch_value(Some(&name))).to_string();
            let features = [&[by_cef.as_str()], DISABLED_FEATURES].concat();
            set("disable-features", features.join(",").trim_start_matches(','));
            if std::env::var(SOFTWARE_ENV).is_ok_and(|value| value == "1") {
                set("enable-unsafe-swiftshader", "");
            }
        }

        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            self.game.clone().map(Process::new)
        }
    }
}

wrap_browser_process_handler! {
    struct Process {
        game: Arc<Game>,
    }

    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            let settings = BrowserSettings {
                background_color: BLACK,
                chrome_status_bubble: State::DISABLED,
                chrome_zoom_bubble: State::DISABLED,
                ..Default::default()
            };
            let view = browser_view_create(
                Some(&mut GameClient::new(Arc::clone(&self.game))),
                Some(&CefString::from(self.game.args.url.as_str())),
                Some(&settings),
                None,
                None,
                Some(&mut GameView::new()),
            );
            window_create_top_level(Some(&mut GameWindow::new(Arc::clone(&self.game), view)));
        }
    }
}

wrap_browser_view_delegate! {
    struct GameView {}

    impl ViewDelegate {}

    impl BrowserViewDelegate {
        fn chrome_toolbar_type(&self, _view: Option<&mut BrowserView>) -> ChromeToolbarType {
            ChromeToolbarType::NONE
        }

        fn browser_runtime_style(&self) -> RuntimeStyle {
            // In the other style of CEF, pages cannot capture the mouse.
            RuntimeStyle::CHROME
        }
    }
}

wrap_window_delegate! {
    struct GameWindow {
        game: Arc<Game>,
        view: Option<BrowserView>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            SIZE
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let (Some(window), Some(view)) = (window, &self.view) else {
                return;
            };
            WINDOW.set(Some(window.clone()));
            window.set_title(Some(&CefString::from(self.game.args.title.as_str())));
            window.set_background_color(BLACK);
            window.add_child_view(Some(&mut View::from(view)));
            window.show();
            view.request_focus();
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            WINDOW.set(None);
        }

        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            let browser = self.view.as_ref().and_then(|view| view.browser());
            let host = browser.and_then(|browser| browser.host());
            // Lets the page go first. The window is closed again when it is gone.
            host.map_or(1, |host| host.try_close_browser())
        }

        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }

        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
    }
}

wrap_client! {
    struct GameClient {
        game: Arc<Game>,
    }

    impl Client {
        fn command_handler(&self) -> Option<CommandHandler> {
            Some(NoCommands::new())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(NoMenu::new())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Display::new())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(NoDownloads::new())
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(Dialogs::new())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(Keys::new(Arc::clone(&self.game)))
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(LifeSpan::new(Arc::clone(&self.game)))
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Requests::new(Arc::clone(&self.game)))
        }
    }
}

wrap_command_handler! {
    struct NoCommands {}

    impl CommandHandler {
        fn on_chrome_command(
            &self,
            _browser: Option<&mut Browser>,
            _command_id: i32,
            _disposition: WindowOpenDisposition,
        ) -> i32 {
            // Such as opening a tab, which would be a window of Chrome's. What is left is in `Keys`.
            1
        }
    }
}

wrap_context_menu_handler! {
    struct NoMenu;

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model {
                model.clear();
            }
        }
    }
}

wrap_display_handler! {
    struct Display {}

    impl DisplayHandler {
        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: i32) {
            with_window(|window| window.set_fullscreen(fullscreen));
        }
    }
}

wrap_download_handler! {
    struct NoDownloads;

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            _url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> i32 {
            eprintln!("The game wanted to save a file, which is not supported");
            0
        }
    }
}

wrap_jsdialog_handler! {
    struct Dialogs;

    impl JsdialogHandler {
        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: i32,
            callback: Option<&mut JsdialogCallback>,
        ) -> i32 {
            // A game that is closed is closed, without a question.
            if let Some(callback) = callback {
                callback.cont(1, None);
            }
            1
        }
    }
}

wrap_keyboard_handler! {
    struct Keys {
        game: Arc<Game>,
    }

    impl KeyboardHandler {
        fn on_pre_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: Option<&mut sys::XEvent>,
            _is_keyboard_shortcut: Option<&mut i32>,
        ) -> i32 {
            let (Some(browser), Some(event)) = (browser, event) else {
                return 0;
            };
            if event.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            let control = event.modifiers & sys::cef_event_flags_t::EVENTFLAG_CONTROL_DOWN.0 != 0;
            match event.windows_key_code {
                KEY_F11 => {
                    with_window(|window| {
                        window.set_fullscreen(i32::from(window.is_fullscreen() == 0));
                    });
                }
                KEY_F12 if self.game.args.author => {
                    if let Some(host) = browser.host() {
                        host.show_dev_tools(None, None, None, None);
                    }
                }
                KEY_R if control && self.game.args.author => browser.reload(),
                _ => return 0,
            }
            1
        }
    }
}

wrap_life_span_handler! {
    struct LifeSpan {
        game: Arc<Game>,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            self.game.refuse(target_url);
            1
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if browser.is_some_and(|browser| browser.is_popup() == 0) {
                quit_message_loop();
            }
        }
    }
}

wrap_request_handler! {
    struct Requests {
        game: Arc<Game>,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _user_gesture: i32,
            _is_redirect: i32,
        ) -> i32 {
            // What a page has in it is its own matter, as in a browser.
            if frame.is_some_and(|frame| frame.is_main() == 0) {
                return 0;
            }
            let url = request.map(|request| CefString::from(&request.url()));
            let to = url.as_ref().map(ToString::to_string).unwrap_or_default();
            if origin(&to).is_some_and(|to| Some(to) == origin(&self.game.args.url)) {
                return 0;
            }
            self.game.refuse(url.as_ref());
            1
        }

        fn on_render_process_terminated(
            &self,
            _browser: Option<&mut Browser>,
            _status: TerminationStatus,
            error_code: i32,
            _error_string: Option<&CefString>,
        ) {
            self.game.fail(&format!("the game crashed: its code is {error_code}"));
        }
    }
}
