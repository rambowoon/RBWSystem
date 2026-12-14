use std::sync::Arc;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use rbw_system::icon::generate_app_icon_rgba;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ShowWindow,
    TogglePinFromMenu,
    ToggleClickThroughFromMenu,
    ToggleUdpFromMenu,
    Quit,
}

/// Owns the Windows System Tray icon and its context menu items.
pub struct TrayController {
    _tray: TrayIcon,
    pin_item: CheckMenuItem,
    click_through_item: CheckMenuItem,
    udp_item: CheckMenuItem,
}

impl TrayController {
    /// Creates the tray icon and wires `TrayIconEvent` / `MenuEvent` to a main-thread callback.
    pub fn new<F>(
        initial_pinned: bool,
        initial_click_through: bool,
        initial_udp: bool,
        dispatch: F,
    ) -> Result<Self, Box<dyn std::error::Error>>
    where
        F: Fn(TrayCommand) + Send + Sync + Clone + 'static,
    {
        let (rgba, width, height) = generate_app_icon_rgba();
        let icon = Icon::from_rgba(rgba, width, height)?;

        let menu = Menu::new();
        let show_item = MenuItem::new("Hiện cửa sổ", true, None);
        let pin_item = CheckMenuItem::new("Hiện Overlay (Pin)", true, initial_pinned, None);
        let click_through_item =
            CheckMenuItem::new("Khóa chuột Overlay", true, initial_click_through, None);
        let udp_item = CheckMenuItem::new("Phát UDP (Port 9876)", true, initial_udp, None);
        let separator = PredefinedMenuItem::separator();
        let quit_item = MenuItem::new("Thoát", true, None);

        menu.append(&show_item)?;
        menu.append(&pin_item)?;
        menu.append(&click_through_item)?;
        menu.append(&udp_item)?;
        menu.append(&separator)?;
        menu.append(&quit_item)?;

        let show_id: MenuId = show_item.id().clone();
        let pin_id: MenuId = pin_item.id().clone();
        let click_through_id: MenuId = click_through_item.id().clone();
        let udp_id: MenuId = udp_item.id().clone();
        let quit_id: MenuId = quit_item.id().clone();

        let tray = TrayIconBuilder::new()
            .with_tooltip("RBW System Monitor")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;

        let tray_dispatch = dispatch.clone();
        TrayIconEvent::set_event_handler(Some(move |event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } => {
                tray_dispatch(TrayCommand::ShowWindow);
            }
            _ => {}
        }));

        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let id = event.id();
            if *id == show_id {
                dispatch(TrayCommand::ShowWindow);
            } else if *id == pin_id {
                dispatch(TrayCommand::TogglePinFromMenu);
            } else if *id == click_through_id {
                dispatch(TrayCommand::ToggleClickThroughFromMenu);
            } else if *id == udp_id {
                dispatch(TrayCommand::ToggleUdpFromMenu);
            } else if *id == quit_id {
                dispatch(TrayCommand::Quit);
            }
        })));

        Ok(Self {
            _tray: tray,
            pin_item,
            click_through_item,
            udp_item,
        })
    }

    /// Returns whether the Overlay (Pin) menu item is currently checked.
    pub fn is_pin_checked(&self) -> bool {
        self.pin_item.is_checked()
    }

    /// Synchronizes the Overlay (Pin) context menu checkmark when toggled from the UI.
    pub fn set_pin_checked(&self, checked: bool) {
        self.pin_item.set_checked(checked);
    }

    /// Returns whether the click-through Overlay menu item is currently checked.
    pub fn is_click_through_checked(&self) -> bool {
        self.click_through_item.is_checked()
    }

    /// Synchronizes the click-through Overlay context menu checkmark when toggled from the UI.
    pub fn set_click_through_checked(&self, checked: bool) {
        self.click_through_item.set_checked(checked);
    }

    /// Returns whether the UDP menu item is currently checked.
    pub fn is_udp_checked(&self) -> bool {
        self.udp_item.is_checked()
    }

    /// Synchronizes the UDP context menu checkmark when toggled from the UI.
    pub fn set_udp_checked(&self, checked: bool) {
        self.udp_item.set_checked(checked);
    }
}
