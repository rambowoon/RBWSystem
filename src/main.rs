#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod tray;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::io::{self, Write};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use slint::{
    Color, ComponentHandle, LogicalSize, Model, ModelRc, PhysicalPosition, SharedString, Timer,
    TimerMode, VecModel,
};
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SystemParametersInfoW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use rbw_system::elevation::{
    acquire_single_instance, close_show_window_handle, configure_overlay_window,
    create_show_window_event, focus_existing_main_window, is_elevated,
    is_start_with_windows_enabled, raise_overlay_topmost, relaunch_as_admin,
    set_start_with_windows, signal_show_window_handle, sync_start_with_windows_entry,
    wait_show_window_handle,
};
use rbw_system::icon::generate_slint_window_icon;
use rbw_system::model::TelemetryPayload;
use rbw_system::settings::AppSettings;
use rbw_system::telemetry::TelemetryCollector;
use rbw_system::theme::{disk_used_color, gpu_temp_color, load_color, smart_health_color};
use rbw_system::udp::{UdpBroadcaster, DEFAULT_UDP_PORT};
use tray::{TrayCommand, TrayController};

slint::include_modules!();

const TELEMETRY_INTERVAL: Duration = Duration::from_millis(500);

struct WorkerState {
    main_visible: bool,
    overlay_visible: bool,
    udp_enabled: bool,
    quit: bool,
}

#[derive(Clone)]
struct WorkerControl {
    inner: Arc<(Mutex<WorkerState>, Condvar)>,
}

impl WorkerControl {
    fn new(main_visible: bool, overlay_visible: bool, udp_enabled: bool) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(WorkerState {
                    main_visible,
                    overlay_visible,
                    udp_enabled,
                    quit: false,
                }),
                Condvar::new(),
            )),
        }
    }

    fn set_main_visible(&self, visible: bool) {
        let (lock, cvar) = &*self.inner;
        if let Ok(mut state) = lock.lock() {
            state.main_visible = visible;
            cvar.notify_all();
        }
    }

    fn is_main_visible(&self) -> bool {
        let (lock, _) = &*self.inner;
        lock.lock().map(|s| s.main_visible).unwrap_or(false)
    }

    fn set_overlay_visible(&self, visible: bool) {
        let (lock, cvar) = &*self.inner;
        if let Ok(mut state) = lock.lock() {
            state.overlay_visible = visible;
            cvar.notify_all();
        }
    }

    fn is_overlay_visible(&self) -> bool {
        let (lock, _) = &*self.inner;
        lock.lock().map(|s| s.overlay_visible).unwrap_or(false)
    }

    fn set_udp_enabled(&self, enabled: bool) {
        let (lock, cvar) = &*self.inner;
        if let Ok(mut state) = lock.lock() {
            state.udp_enabled = enabled;
            cvar.notify_all();
        }
    }

    fn request_quit(&self) {
        let (lock, cvar) = &*self.inner;
        if let Ok(mut state) = lock.lock() {
            state.quit = true;
            cvar.notify_all();
        }
    }
}

enum RunMode {
    Gui {
        smoke_test: bool,
        no_auto_elevate: bool,
        force_show: bool,
        autostart: bool,
    },
    CliTicks(u64),
}

fn parse_run_mode() -> RunMode {
    let mut smoke_test = false;
    let mut no_auto_elevate = false;
    let mut force_show = false;
    let mut autostart = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--ticks" {
            if let Some(val) = args.next() {
                if let Ok(n) = val.parse::<u64>() {
                    return RunMode::CliTicks(n.max(1));
                }
            }
        } else if arg == "--smoke-ui" {
            smoke_test = true;
        } else if arg == "--no-auto-elevate" {
            no_auto_elevate = true;
        } else if arg == "--show-window" {
            force_show = true;
        } else if arg == "--autostart" {
            autostart = true;
        }
    }
    RunMode::Gui {
        smoke_test,
        no_auto_elevate,
        force_show,
        autostart,
    }
}

fn main() {
    match parse_run_mode() {
        RunMode::CliTicks(ticks) => run_cli_ticks(ticks),
        RunMode::Gui {
            smoke_test,
            no_auto_elevate,
            force_show,
            autostart,
        } => {
            if let Err(err) = run_gui(smoke_test, no_auto_elevate, force_show, autostart) {
                eprintln!("[rbw-system] GUI error: {err}");
                std::process::exit(1);
            }
        }
    }
}

fn run_cli_ticks(max_ticks: u64) {
    let mut collector = TelemetryCollector::new();
    let mut broadcaster =
        UdpBroadcaster::new(DEFAULT_UDP_PORT).expect("failed to initialize UDP broadcaster");

    eprintln!(
        "[rbw-system] CLI mode | NVML GPU: {} | UDP port {} targets: {:?}",
        if collector.gpu_available() {
            "active"
        } else {
            "DXGI+PDH fallback"
        },
        DEFAULT_UDP_PORT,
        broadcaster.targets()
    );

    let interval = TELEMETRY_INTERVAL;
    let mut next_tick = Instant::now();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for _ in 0..max_ticks {
        let now = Instant::now();
        if next_tick > now {
            std::thread::sleep(next_tick - now);
        }
        next_tick += interval;

        let payload = collector.collect();
        let _ = broadcaster.broadcast(&payload);
        if let Ok(json) = serde_json::to_string_pretty(&payload) {
            let _ = writeln!(out, "{json}");
            let _ = out.flush();
        }
    }
}

fn run_gui(
    smoke_test: bool,
    no_auto_elevate: bool,
    force_show: bool,
    autostart: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut initial_guard = if smoke_test {
        None
    } else {
        match acquire_single_instance(no_auto_elevate) {
            Some(guard) => Some(guard),
            None => {
                focus_existing_main_window();
                return Ok(());
            }
        }
    };

    let mut initial_settings = if smoke_test {
        AppSettings::default()
    } else {
        AppSettings::load()
    };

    if !smoke_test {
        initial_settings.start_with_windows = sync_start_with_windows_entry();
    }

    if !smoke_test
        && !no_auto_elevate
        && initial_settings.run_as_admin
        && !is_elevated()
    {
        drop(initial_guard.take());
        let args = if force_show {
            "--no-auto-elevate --show-window"
        } else if autostart {
            "--no-auto-elevate --autostart"
        } else {
            "--no-auto-elevate"
        };
        if relaunch_as_admin(args) {
            return Ok(());
        }
        initial_guard = acquire_single_instance(false);
    }

    let instance_guard = Rc::new(RefCell::new(initial_guard));
    let start_main_visible =
        smoke_test || force_show || !(autostart && initial_settings.start_minimized_to_tray);
    let start_overlay_visible = !smoke_test && initial_settings.pinned;
    let start_click_through = initial_settings.overlay_click_through;
    let start_udp = initial_settings.udp_enabled;

    let settings = Rc::new(RefCell::new(initial_settings));

    let app = AppWindow::new()?;
    app.set_window_icon(generate_slint_window_icon());
    app.set_is_admin(is_elevated());

    let overlay = MiniOverlay::new()?;
    let overlay_positioned = Rc::new(Cell::new(false));
    let pos_save_timer = Rc::new(Timer::default());
    let overlay_topmost_timer = Rc::new(Timer::default());
    let overlay_topmost_running = Rc::new(Cell::new(false));

    apply_settings_to_ui(&app, &overlay, &settings.borrow());

    let control = WorkerControl::new(start_main_visible, start_overlay_visible, start_udp);
    let auto_switch_timer = Rc::new(Timer::default());
    let smoke_failed = Rc::new(Cell::new(false));

    let sync_overlay_window_state = {
        let overlay_weak = overlay.as_weak();
        let control = control.clone();
        let settings = settings.clone();
        let topmost_timer = overlay_topmost_timer.clone();
        let topmost_running = overlay_topmost_running.clone();
        Rc::new(move || {
            let locked = !control.is_main_visible() || settings.borrow().overlay_click_through;
            if let Some(overlay) = overlay_weak.upgrade() {
                overlay.set_locked(locked);
            }
            if control.is_overlay_visible() {
                configure_overlay_window(locked);
                if !topmost_running.get() {
                    topmost_timer.start(TimerMode::Repeated, Duration::from_millis(400), || {
                        raise_overlay_topmost();
                    });
                    topmost_running.set(true);
                }
            } else if topmost_running.get() {
                topmost_timer.stop();
                topmost_running.set(false);
            }
        })
    };

    let tray = Rc::new(TrayController::new(
        start_overlay_visible,
        start_click_through,
        start_udp,
        |cmd| {
            let _ = slint::invoke_from_event_loop(move || {
                dispatch_tray_command(cmd);
            });
        },
    )?);

    let set_overlay_active = {
        let app_weak = app.as_weak();
        let overlay_weak = overlay.as_weak();
        let control = control.clone();
        let tray = tray.clone();
        let settings = settings.clone();
        let overlay_positioned = overlay_positioned.clone();
        let sync_overlay = sync_overlay_window_state.clone();
        Rc::new(move |active: bool| {
            let (Some(app), Some(overlay)) = (app_weak.upgrade(), overlay_weak.upgrade()) else {
                return;
            };
            control.set_overlay_visible(active);
            app.set_pinned(active);
            tray.set_pin_checked(active);

            {
                let mut s = settings.borrow_mut();
                if s.pinned != active {
                    s.pinned = active;
                    if !smoke_test {
                        s.save();
                    }
                }
            }

            if active {
                {
                    let s = settings.borrow();
                    apply_settings_to_ui(&app, &overlay, &s);
                    if !overlay_positioned.get() {
                        if let Some((x, y)) = s.overlay_pos {
                            let (cx, cy) = clamp_overlay_pos(x, y, &overlay, &s);
                            overlay.window().set_position(PhysicalPosition::new(cx, cy));
                        } else {
                            position_overlay_top_right(&overlay, &s);
                        }
                        overlay_positioned.set(true);
                    }
                }
                let _ = overlay.show();
                sync_overlay();
            } else {
                let _ = overlay.window().hide();
                sync_overlay();
            }
        })
    };

    let restore_main_window = {
        let app_weak = app.as_weak();
        let control = control.clone();
        let auto_timer = auto_switch_timer.clone();
        let sync_overlay = sync_overlay_window_state.clone();
        Rc::new(move || {
            let Some(app) = app_weak.upgrade() else {
                return;
            };
            control.set_main_visible(true);
            let _ = app.show();
            app.window().set_minimized(false);
            sync_auto_switch_timer(&app, &control, &auto_timer);
            sync_overlay();
        })
    };

    register_tray_dispatcher({
        let app_weak = app.as_weak();
        let control = control.clone();
        let auto_timer = auto_switch_timer.clone();
        let topmost_timer = overlay_topmost_timer.clone();
        let topmost_running = overlay_topmost_running.clone();
        let tray = tray.clone();
        let restore_main = restore_main_window.clone();
        let set_overlay = set_overlay_active.clone();
        let sync_overlay = sync_overlay_window_state.clone();
        let settings = settings.clone();
        move |cmd| {
            let Some(app) = app_weak.upgrade() else {
                return;
            };
            match cmd {
                TrayCommand::ShowWindow => restore_main(),
                TrayCommand::TogglePinFromMenu => {
                    let checked = tray.is_pin_checked();
                    set_overlay(checked);
                }
                TrayCommand::ToggleClickThroughFromMenu => {
                    let checked = tray.is_click_through_checked();
                    app.set_opt_overlay_click_through(checked);
                    {
                        let mut s = settings.borrow_mut();
                        s.overlay_click_through = checked;
                        if !smoke_test {
                            s.save();
                        }
                    }
                    sync_overlay();
                }
                TrayCommand::ToggleUdpFromMenu => {
                    let checked = tray.is_udp_checked();
                    app.set_udp_enabled(checked);
                    control.set_udp_enabled(checked);
                    let mut s = settings.borrow_mut();
                    s.udp_enabled = checked;
                    if !smoke_test {
                        s.save();
                    }
                }
                TrayCommand::Quit => {
                    control.request_quit();
                    auto_timer.stop();
                    topmost_timer.stop();
                    topmost_running.set(false);
                    let _ = slint::quit_event_loop();
                }
            }
        }
    });

    app.on_tab_manually_selected({
        let app_weak = app.as_weak();
        let control = control.clone();
        let auto_timer = auto_switch_timer.clone();
        move |tab| {
            if let Some(app) = app_weak.upgrade() {
                app.set_active_tab(tab);
                sync_auto_switch_timer(&app, &control, &auto_timer);
            }
        }
    });

    app.on_toggle_auto_switch({
        let app_weak = app.as_weak();
        let control = control.clone();
        let auto_timer = auto_switch_timer.clone();
        let settings = settings.clone();
        move || {
            if let Some(app) = app_weak.upgrade() {
                let next = !app.get_auto_switch();
                app.set_auto_switch(next);
                {
                    let mut s = settings.borrow_mut();
                    s.auto_switch = next;
                    if !smoke_test {
                        s.save();
                    }
                }
                sync_auto_switch_timer(&app, &control, &auto_timer);
            }
        }
    });

    app.on_toggle_udp({
        let app_weak = app.as_weak();
        let control = control.clone();
        let tray = tray.clone();
        let settings = settings.clone();
        move || {
            if let Some(app) = app_weak.upgrade() {
                let next = !app.get_udp_enabled();
                app.set_udp_enabled(next);
                control.set_udp_enabled(next);
                tray.set_udp_checked(next);
                let mut s = settings.borrow_mut();
                s.udp_enabled = next;
                if !smoke_test {
                    s.save();
                }
            }
        }
    });

    app.on_toggle_pin({
        let control = control.clone();
        let set_overlay = set_overlay_active.clone();
        move || {
            let next = !control.is_overlay_visible();
            set_overlay(next);
        }
    });

    let apply_and_persist_settings = {
        let app_weak = app.as_weak();
        let overlay_weak = overlay.as_weak();
        let settings = settings.clone();
        let overlay_positioned = overlay_positioned.clone();
        let sync_overlay = sync_overlay_window_state.clone();
        Rc::new(move |mutator: Box<dyn FnOnce(&mut AppSettings)>| {
            {
                let mut s = settings.borrow_mut();
                mutator(&mut s);
                *s = s.clone().normalized();
                if let (Some(app), Some(overlay)) = (app_weak.upgrade(), overlay_weak.upgrade()) {
                    apply_settings_to_ui(&app, &overlay, &s);
                    if overlay_positioned.get() {
                        let pos = overlay.window().position();
                        let (cx, cy) = clamp_overlay_pos(pos.x, pos.y, &overlay, &s);
                        if (cx, cy) != (pos.x, pos.y) {
                            overlay.window().set_position(PhysicalPosition::new(cx, cy));
                            if s.overlay_pos.is_some() {
                                s.overlay_pos = Some((cx, cy));
                            }
                        }
                    }
                    LAST_PAYLOAD.with(|slot| {
                        if let Some(ref payload) = *slot.borrow() {
                            apply_payload_to_ui(&app, payload, s.light_mode);
                            apply_payload_to_overlay(&overlay, payload, s.light_mode);
                        }
                    });
                }
                if !smoke_test {
                    s.save();
                }
            }
            sync_overlay();
        })
    };

    app.on_set_light_mode({
        let apply = apply_and_persist_settings.clone();
        move |light| {
            apply(Box::new(move |s| s.light_mode = light));
        }
    });

    app.on_set_overlay_vertical({
        let apply = apply_and_persist_settings.clone();
        move |vertical| {
            apply(Box::new(move |s| s.overlay_vertical = vertical));
        }
    });

    app.on_toggle_overlay_click_through({
        let apply = apply_and_persist_settings.clone();
        let tray = tray.clone();
        move || {
            let tray_sync = tray.clone();
            apply(Box::new(move |s| {
                s.overlay_click_through = !s.overlay_click_through;
                tray_sync.set_click_through_checked(s.overlay_click_through);
            }));
        }
    });

    app.on_set_overlay_opacity({
        let apply = apply_and_persist_settings.clone();
        move |opacity| {
            let clamped = opacity.clamp(20, 100) as u8;
            apply(Box::new(move |s| s.overlay_opacity = clamped));
        }
    });

    app.on_toggle_overlay_item({
        let apply = apply_and_persist_settings.clone();
        move |item| {
            let key = item.to_string();
            apply(Box::new(move |s| match key.as_str() {
                "cpu" => s.show_cpu = !s.show_cpu,
                "cpu_clock" => s.show_cpu_clock = !s.show_cpu_clock,
                "gpu" => s.show_gpu = !s.show_gpu,
                "gpu_temp" => s.show_gpu_temp = !s.show_gpu_temp,
                "ram" => s.show_ram = !s.show_ram,
                "vram" => s.show_vram = !s.show_vram,
                "net" => s.show_net = !s.show_net,
                _ => {}
            }));
        }
    });

    app.on_toggle_run_as_admin({
        let apply = apply_and_persist_settings.clone();
        move || {
            apply(Box::new(|s| s.run_as_admin = !s.run_as_admin));
        }
    });

    app.on_toggle_start_with_windows({
        let apply = apply_and_persist_settings.clone();
        let settings = settings.clone();
        move || {
            let next = !settings.borrow().start_with_windows;
            if smoke_test || set_start_with_windows(next) {
                apply(Box::new(move |s| s.start_with_windows = next));
            } else {
                let actual = is_start_with_windows_enabled();
                apply(Box::new(move |s| s.start_with_windows = actual));
            }
        }
    });

    app.on_toggle_start_minimized({
        let apply = apply_and_persist_settings.clone();
        move || {
            apply(Box::new(|s| s.start_minimized_to_tray = !s.start_minimized_to_tray));
        }
    });

    app.on_restart_as_admin({
        let control = control.clone();
        let auto_timer = auto_switch_timer.clone();
        let topmost_timer = overlay_topmost_timer.clone();
        let topmost_running = overlay_topmost_running.clone();
        let instance_guard = instance_guard.clone();
        move || {
            let prev_guard = instance_guard.borrow_mut().take();
            drop(prev_guard);
            if relaunch_as_admin("--no-auto-elevate --show-window") {
                control.request_quit();
                auto_timer.stop();
                topmost_timer.stop();
                topmost_running.set(false);
                let _ = slint::quit_event_loop();
            } else if !smoke_test {
                *instance_guard.borrow_mut() = acquire_single_instance(false);
            }
        }
    });

    overlay.on_drag_delta({
        let overlay_weak = overlay.as_weak();
        let control = control.clone();
        let settings = settings.clone();
        let pos_save_timer = pos_save_timer.clone();
        move |dx, dy| {
            if !control.is_main_visible() || settings.borrow().overlay_click_through {
                return;
            }
            if let Some(overlay) = overlay_weak.upgrade() {
                let scale = overlay.window().scale_factor().max(1.0);
                let pos = overlay.window().position();
                let raw_x = pos.x + (dx * scale).round() as i32;
                let raw_y = pos.y + (dy * scale).round() as i32;
                let (new_x, new_y) = {
                    let mut s = settings.borrow_mut();
                    let clamped = clamp_overlay_pos(raw_x, raw_y, &overlay, &s);
                    s.overlay_pos = Some(clamped);
                    clamped
                };
                overlay
                    .window()
                    .set_position(PhysicalPosition::new(new_x, new_y));
                if !smoke_test {
                    let settings_timer = settings.clone();
                    pos_save_timer.start(
                        TimerMode::SingleShot,
                        Duration::from_millis(450),
                        move || {
                            settings_timer.borrow().save();
                        },
                    );
                }
            }
        }
    });

    // Closing main window hides ONLY the main window to tray and locks the pinned overlay (pointer-events: none)!
    app.window().on_close_requested({
        let control = control.clone();
        let auto_timer = auto_switch_timer.clone();
        let sync_overlay = sync_overlay_window_state.clone();
        move || {
            control.set_main_visible(false);
            auto_timer.stop();
            sync_overlay();
            slint::CloseRequestResponse::HideWindow
        }
    });

    let worker_handle = spawn_telemetry_worker(app.as_weak(), overlay.as_weak(), control.clone());

    let show_quit_flag = Arc::new(AtomicBool::new(false));
    let show_event_handle = if smoke_test {
        None
    } else {
        create_show_window_event()
    };
    let show_waiter_thread = show_event_handle.map(|raw| {
        let quit_flag = Arc::clone(&show_quit_flag);
        std::thread::Builder::new()
            .name("rbw-show-waiter".to_string())
            .spawn(move || {
                while wait_show_window_handle(raw) {
                    if quit_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let _ = slint::invoke_from_event_loop(|| {
                        dispatch_tray_command(TrayCommand::ShowWindow);
                    });
                }
            })
            .expect("failed to spawn show-window waiter thread")
    });

    if start_main_visible {
        app.show()?;
        sync_auto_switch_timer(&app, &control, &auto_switch_timer);
    }

    if start_overlay_visible {
        {
            let s = settings.borrow();
            if let Some((x, y)) = s.overlay_pos {
                let (cx, cy) = clamp_overlay_pos(x, y, &overlay, &s);
                overlay.window().set_position(PhysicalPosition::new(cx, cy));
            } else {
                position_overlay_top_right(&overlay, &s);
            }
            overlay_positioned.set(true);
        }
        let _ = overlay.show();
    }
    sync_overlay_window_state();

    let _smoke_timers = if smoke_test {
        let phase1 = Rc::new(Timer::default());
        let phase2 = Rc::new(Timer::default());

        let app_weak = app.as_weak();
        let overlay_weak = overlay.as_weak();
        let control_p1 = control.clone();
        let auto_timer_p1 = auto_switch_timer.clone();
        let smoke_failed_p1 = smoke_failed.clone();
        let set_overlay_p1 = set_overlay_active.clone();
        let apply_p1 = apply_and_persist_settings.clone();
        let phase2_ref = phase2.clone();

        phase1.start(
            TimerMode::SingleShot,
            Duration::from_millis(2200),
            move || {
                if let Some(app) = app_weak.upgrade() {
                    let ram_ok = app.get_ram_total_text().as_str() != "0.0";
                    let clock_ok = app.get_cpu_clock_num().as_str() != "0.00";
                    let disks_ok = app.get_disks().row_count() > 0;
                    if !ram_ok || !clock_ok || !disks_ok {
                        smoke_failed_p1.set(true);
                    }

                    // Pin creates corner overlay while main window stays open, then user closes main window to tray.
                    set_overlay_p1(true);
                    if !control_p1.is_overlay_visible() {
                        smoke_failed_p1.set(true);
                    }

                    control_p1.set_main_visible(false);
                    auto_timer_p1.stop();
                    let _ = app.window().hide();
                    if !control_p1.is_overlay_visible() {
                        smoke_failed_p1.set(true);
                    }
                } else {
                    smoke_failed_p1.set(true);
                }

                let overlay_weak2 = overlay_weak.clone();
                let control_p2 = control_p1.clone();
                let smoke_failed_p2 = smoke_failed_p1.clone();
                let apply_p2 = apply_p1.clone();
                let set_overlay_p2 = set_overlay_p1.clone();

                phase2_ref.start(
                    TimerMode::SingleShot,
                    Duration::from_millis(1200),
                    move || {
                        if let Some(overlay) = overlay_weak2.upgrade() {
                            if overlay.get_ram_pct() == 0 {
                                smoke_failed_p2.set(true);
                            }
                            apply_p2(Box::new(|s| {
                                s.overlay_vertical = true;
                                s.light_mode = true;
                                s.overlay_opacity = 60;
                                s.show_cpu_clock = true;
                            }));
                            if !overlay.get_vertical_mode() {
                                smoke_failed_p2.set(true);
                            }
                        } else {
                            smoke_failed_p2.set(true);
                        }

                        set_overlay_p2(false);
                        control_p2.request_quit();
                        let _ = slint::quit_event_loop();
                    },
                );
            },
        );
        Some((phase1, phase2))
    } else {
        None
    };

    slint::run_event_loop_until_quit()?;

    show_quit_flag.store(true, Ordering::Release);
    if let Some(raw) = show_event_handle {
        signal_show_window_handle(raw);
        if let Some(handle) = show_waiter_thread {
            let _ = handle.join();
        }
        close_show_window_handle(raw);
    }

    let _ = overlay.window().hide();
    let _ = app.window().hide();
    clear_tray_dispatcher();
    LAST_PAYLOAD.with(|slot| *slot.borrow_mut() = None);
    control.request_quit();
    let _ = worker_handle.join();

    if smoke_failed.get() {
        return Err("smoke test failed: telemetry, settings, or independent overlay check failed".into());
    }

    Ok(())
}

fn apply_settings_to_ui(app: &AppWindow, overlay: &MiniOverlay, s: &AppSettings) {
    app.set_light_mode(s.light_mode);
    app.set_overlay_vertical(s.overlay_vertical);
    app.set_opt_overlay_click_through(s.overlay_click_through);
    app.set_overlay_opacity(s.overlay_opacity as i32);
    app.set_pinned(s.pinned);
    app.set_udp_enabled(s.udp_enabled);
    app.set_auto_switch(s.auto_switch);
    app.set_opt_run_as_admin(s.run_as_admin);
    app.set_opt_start_with_windows(s.start_with_windows);
    app.set_opt_start_minimized(s.start_minimized_to_tray);
    app.set_opt_show_cpu(s.show_cpu);
    app.set_opt_show_cpu_clock(s.show_cpu_clock);
    app.set_opt_show_gpu(s.show_gpu);
    app.set_opt_show_gpu_temp(s.show_gpu_temp);
    app.set_opt_show_ram(s.show_ram);
    app.set_opt_show_vram(s.show_vram);
    app.set_opt_show_net(s.show_net);

    let alpha = (s.overlay_opacity.clamp(20, 100) as f32) / 100.0;
    let (effective_alpha, bg_base, border_base, label_col, value_col, net_down_col, net_up_col) =
        if s.light_mode {
            // Raise floor opacity in Light Mode so frosted light card remains legible over dark apps.
            let light_alpha = 0.55 + ((alpha - 0.20) / 0.80) * 0.45;
            (
                light_alpha.clamp(0.55, 1.0),
                Color::from_rgb_u8(0xF8, 0xFA, 0xFC),
                Color::from_rgb_u8(0x0F, 0x17, 0x2A).with_alpha(0.22),
                Color::from_rgb_u8(0x1E, 0x29, 0x3B),
                Color::from_rgb_u8(0x02, 0x84, 0xC7),
                Color::from_rgb_u8(0x02, 0x84, 0xC7),
                Color::from_rgb_u8(0x16, 0xA3, 0x4A),
            )
        } else {
            (
                alpha,
                Color::from_rgb_u8(0x0B, 0x0E, 0x14),
                Color::from_rgb_u8(0x94, 0xA3, 0xB8).with_alpha(0.28),
                Color::from_rgb_u8(0x94, 0xA3, 0xB8),
                Color::from_rgb_u8(0x38, 0xBD, 0xF8),
                Color::from_rgb_u8(0x38, 0xBD, 0xF8),
                Color::from_rgb_u8(0x22, 0xC5, 0x5E),
            )
        };

    overlay.set_bg_color(bg_base.with_alpha(effective_alpha));
    overlay.set_border_color(border_base);
    overlay.set_label_color(label_col);
    overlay.set_value_color(value_col);
    overlay.set_net_down_color(net_down_col);
    overlay.set_net_up_color(net_up_col);

    overlay.set_vertical_mode(s.overlay_vertical);
    overlay.set_show_cpu(s.show_cpu);
    overlay.set_show_cpu_clock(s.show_cpu_clock);
    overlay.set_show_gpu(s.show_gpu);
    overlay.set_show_gpu_temp(s.show_gpu_temp);
    overlay.set_show_ram(s.show_ram);
    overlay.set_show_vram(s.show_vram);
    overlay.set_show_net(s.show_net);

    let (w, h) = s.overlay_logical_size();
    overlay.window().set_size(LogicalSize::new(w, h));
}

fn position_overlay_top_right(overlay: &MiniOverlay, s: &AppSettings) {
    let mut work_area = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work_area as *mut RECT).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }

    let (logical_w, _) = s.overlay_logical_size();
    let scale = overlay.window().scale_factor().max(1.0);
    let overlay_phys_w = (logical_w * scale).round() as i32;
    let margin = (16.0 * scale).round() as i32;

    let x = (work_area.right - overlay_phys_w - margin).max(work_area.left + margin);
    let y = work_area.top + margin;
    overlay
        .window()
        .set_position(PhysicalPosition::new(x, y));
}

fn clamp_overlay_pos(x: i32, y: i32, overlay: &MiniOverlay, s: &AppSettings) -> (i32, i32) {
    let (vx, vy, vw, vh) = unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw > 0 && vh > 0 {
            (vx, vy, vw, vh)
        } else {
            (0, 0, 1920, 1080)
        }
    };

    let (lw, lh) = s.overlay_logical_size();
    let scale = overlay.window().scale_factor().max(1.0);
    let ow = (lw * scale).round() as i32;
    let oh = (lh * scale).round() as i32;

    let clamped_x = x.clamp(vx, (vx + vw - ow).max(vx));
    let clamped_y = y.clamp(vy, (vy + vh - oh).max(vy));
    (clamped_x, clamped_y)
}

type TrayDispatcher = Box<dyn Fn(TrayCommand)>;

thread_local! {
    static TRAY_DISPATCHER: RefCell<Option<TrayDispatcher>> = const { RefCell::new(None) };
    static LAST_PAYLOAD: RefCell<Option<TelemetryPayload>> = const { RefCell::new(None) };
}

fn register_tray_dispatcher(handler: impl Fn(TrayCommand) + 'static) {
    TRAY_DISPATCHER.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(handler));
    });
}

fn dispatch_tray_command(cmd: TrayCommand) {
    TRAY_DISPATCHER.with(|slot| {
        if let Some(ref handler) = *slot.borrow() {
            handler(cmd);
        }
    });
}

fn clear_tray_dispatcher() {
    TRAY_DISPATCHER.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn sync_auto_switch_timer(app: &AppWindow, control: &WorkerControl, timer: &Timer) {
    if app.get_auto_switch() && control.is_main_visible() {
        let app_weak = app.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_secs(15), move || {
            if let Some(app) = app_weak.upgrade() {
                let cur = app.get_active_tab();
                if cur < 2 {
                    app.set_active_tab(if cur == 0 { 1 } else { 0 });
                }
            }
        });
    } else {
        timer.stop();
    }
}

fn spawn_telemetry_worker(
    app_weak: slint::Weak<AppWindow>,
    overlay_weak: slint::Weak<MiniOverlay>,
    control: WorkerControl,
) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("rbw-telemetry".to_string())
        .spawn(move || {
            let mut collector = TelemetryCollector::new();
            let mut broadcaster = UdpBroadcaster::new(DEFAULT_UDP_PORT).ok();
            let interval = TELEMETRY_INTERVAL;

            loop {
                let udp_enabled = {
                    let (lock, cvar) = &*control.inner;
                    let mut guard = match lock.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    while !guard.quit
                        && !guard.main_visible
                        && !guard.overlay_visible
                        && !guard.udp_enabled
                    {
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                    if guard.quit {
                        break;
                    }
                    guard.udp_enabled
                };

                let cycle_start = Instant::now();
                let payload = collector.collect();

                if udp_enabled {
                    if let Some(ref mut udp) = broadcaster {
                        udp.set_enabled(true);
                        let _ = udp.broadcast(&payload);
                    }
                }

                let push_main = control.is_main_visible();
                let push_overlay = control.is_overlay_visible();

                if push_main || push_overlay {
                    let app_w = app_weak.clone();
                    let ov_w = overlay_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        let light_mode = app_w
                            .upgrade()
                            .map(|a| a.get_light_mode())
                            .unwrap_or(false);

                        if push_main {
                            if let Some(app) = app_w.upgrade() {
                                apply_payload_to_ui(&app, &payload, light_mode);
                            }
                        }
                        if push_overlay {
                            if let Some(overlay) = ov_w.upgrade() {
                                apply_payload_to_overlay(&overlay, &payload, light_mode);
                            }
                        }

                        LAST_PAYLOAD.with(|slot| {
                            *slot.borrow_mut() = Some(payload);
                        });
                    });
                }

                let elapsed = cycle_start.elapsed();
                if elapsed < interval {
                    let wait_for = interval - elapsed;
                    let (lock, cvar) = &*control.inner;
                    if let Ok(guard) = lock.lock() {
                        if !guard.quit {
                            let _ = cvar.wait_timeout(guard, wait_for);
                        }
                    }
                }
            }
        })
        .expect("failed to spawn telemetry worker thread")
}

fn format_net_speed(mbps: f64) -> String {
    if mbps > 0.0 && mbps < 0.1 {
        format!("{:.2}", mbps)
    } else {
        format!("{:.1}", mbps)
    }
}

fn compute_ram_pct(payload: &TelemetryPayload) -> u32 {
    if payload.ram_total_gb > 0.0 {
        ((payload.ram_used_gb / payload.ram_total_gb) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u32
    } else {
        0
    }
}

fn compute_vram_pct(payload: &TelemetryPayload) -> u32 {
    if payload.vram_total_gb > 0.0 {
        ((payload.vram_used_gb / payload.vram_total_gb) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u32
    } else {
        0
    }
}

fn apply_payload_to_overlay(overlay: &MiniOverlay, payload: &TelemetryPayload, light_mode: bool) {
    let cpu_pct = payload.cpu_load.min(100);
    let gpu_pct = payload.gpu_load.min(100);
    let ram_pct = compute_ram_pct(payload);
    let vram_pct = compute_vram_pct(payload);

    overlay.set_cpu_load(cpu_pct as i32);
    overlay.set_cpu_color(load_color(cpu_pct).to_themed_slint_color(light_mode));
    overlay.set_cpu_clock_text(SharedString::from(format!("{:.2}", payload.cpu_clock_ghz)));

    overlay.set_gpu_load(gpu_pct as i32);
    overlay.set_gpu_color(load_color(gpu_pct).to_themed_slint_color(light_mode));
    overlay.set_gpu_temp(payload.gpu_temp);
    if payload.gpu_temp >= 0 {
        overlay.set_gpu_temp_color(
            gpu_temp_color(payload.gpu_temp as u32).to_themed_slint_color(light_mode),
        );
    }

    overlay.set_ram_pct(ram_pct as i32);
    overlay.set_ram_color(load_color(ram_pct).to_themed_slint_color(light_mode));

    overlay.set_vram_pct(vram_pct as i32);
    overlay.set_vram_color(load_color(vram_pct).to_themed_slint_color(light_mode));

    overlay.set_net_down_text(SharedString::from(format_net_speed(payload.net_down_mbps)));
    overlay.set_net_up_text(SharedString::from(format_net_speed(payload.net_up_mbps)));
}

fn apply_payload_to_ui(app: &AppWindow, payload: &TelemetryPayload, light_mode: bool) {
    let cpu_pct = payload.cpu_load.min(100);
    app.set_cpu_load(cpu_pct as i32);
    app.set_cpu_color(load_color(cpu_pct).to_themed_slint_color(light_mode));
    app.set_cpu_clock_num(SharedString::from(format!("{:.2}", payload.cpu_clock_ghz)));

    let gpu_pct = payload.gpu_load.min(100);
    app.set_gpu_load(gpu_pct as i32);
    app.set_gpu_color(load_color(gpu_pct).to_themed_slint_color(light_mode));
    app.set_gpu_temp(payload.gpu_temp);
    if payload.gpu_temp >= 0 {
        app.set_gpu_temp_color(
            gpu_temp_color(payload.gpu_temp as u32).to_themed_slint_color(light_mode),
        );
    }
    app.set_gpu_power(payload.gpu_power_w);
    app.set_gpu_clock(payload.gpu_clock_mhz);

    let ram_pct = compute_ram_pct(payload);
    app.set_ram_pct(ram_pct as i32);
    app.set_ram_color(load_color(ram_pct).to_themed_slint_color(light_mode));
    app.set_ram_used_text(SharedString::from(format!("{:.1}", payload.ram_used_gb)));
    app.set_ram_total_text(SharedString::from(format!("{:.1}", payload.ram_total_gb)));

    let vram_pct = compute_vram_pct(payload);
    app.set_vram_pct(vram_pct as i32);
    app.set_vram_color(load_color(vram_pct).to_themed_slint_color(light_mode));
    app.set_vram_used_text(SharedString::from(format!("{:.1}", payload.vram_used_gb)));
    app.set_vram_total_text(SharedString::from(format!("{:.1}", payload.vram_total_gb)));

    app.set_net_down_text(SharedString::from(format_net_speed(payload.net_down_mbps)));
    app.set_net_up_text(SharedString::from(format_net_speed(payload.net_up_mbps)));

    let cards: Vec<DiskCardData> = payload
        .disks
        .iter()
        .map(|d| DiskCardData {
            letters: SharedString::from(d.letters.as_str()),
            bus: SharedString::from(d.bus.as_str()),
            health_pct: d.health_pct.min(100) as i32,
            health_status: SharedString::from(d.health_status.as_str()),
            health_color: smart_health_color(d.health_pct).to_themed_slint_color(light_mode),
            read_text: SharedString::from(format!("{:.1}", d.read_mbs)),
            write_text: SharedString::from(format!("{:.1}", d.write_mbs)),
            free_num_text: SharedString::from(format!("{}", d.free_gb)),
            used_summary_text: SharedString::from(format!(
                "{} of {} GB used",
                d.used_gb, d.total_gb
            )),
            used_pct: d.used_pct.min(100) as i32,
            used_color: disk_used_color(d.used_pct).to_themed_slint_color(light_mode),
        })
        .collect();

    app.set_disks(ModelRc::new(VecModel::from(cards)));
}
