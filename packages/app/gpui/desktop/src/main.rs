rn_gpui_module::include_specs!();

mod services;

fn main() {
    #[cfg(target_os = "macos")]
    {
        if services::login_shell::print_if_asked() {
            return;
        }
        services::paths::fix_app_folder();
        services::locale::set_icu_default();
        services::logs::record_panics();
        services::launch::run_cli_if_asked();
        services::recovery::install();
        services::windows::install();
        services::migration::import_once();
    }
    #[cfg(not(target_os = "macos"))]
    react_native_gpui::register_menu_action("file:new-window", |cx| {
        let _ = react_native_gpui::open_app_window(cx, Default::default());
    });
    react_native_gpui::register_module(native_paseo_desktop_module::<services::PaseoDesktop>());
    react_native_gpui::register_module(native_paseo_replica_database_module::<
        services::replica_database::PaseoReplicaDatabase,
    >());
    react_native_gpui::register_module(native_paseo_compression_module::<
        services::compression::PaseoCompression,
    >());
    rn_gpui_autolink::ensure_linked();
    // A debug build knows where its own bundle is; a release build does not, and
    // must not: the path would name the machine that built it. A packaged release
    // app resolves the bundle beside its executable instead.
    #[cfg(debug_assertions)]
    if std::env::var_os("RN_GPUI_BUNDLE").is_none() {
        std::env::set_var("RN_GPUI_BUNDLE", env!("RN_GPUI_DEFAULT_BUNDLE"));
    }
    let config = react_native_gpui::DesktopAppConfig::from_env_with_defaults(
        env!("RN_GPUI_APP_NAME"),
        env!("RN_GPUI_APP_ID"),
    )
    .js_engine("v8")
    // On macOS, disable GPUI canvas glyph dilation (matching Electron's
    // `-webkit-font-smoothing: antialiased`) without modifying `AppleFontSmoothing`
    // or thinning native AppKit menus; no-op on other platforms.
    .font_smoothing(false)
    .browser_scrolling(true)
    .group_arrow_keys(false)
    // The Electron app has one layout for every language of the system.
    .supports_rtl(false)
    // As a macOS app does, Paseo stays open without a window. The Dock icon opens
    // one again.
    .quit_on_last_window_closed(!cfg!(target_os = "macos"))
    .multiple_windows(true)
    .url_schemes(&["paseo"])
    // The variable is the Electron app's, for running a second copy on the same data.
    .single_instance(std::env::var("PASEO_DISABLE_SINGLE_INSTANCE_LOCK").as_deref() != Ok("1"));
    let app_id = config.app_id.clone();
    let config = config.configure_window(move |options| {
        // GPUI window options are public: titlebar, resizability, display,
        // decorations, min size, and other native window behavior.
        options.is_resizable = true;
        options.app_id = Some(app_id);
        #[cfg(target_os = "linux")]
        {
            options.icon = linux_window_icon();
        }
    });

    #[cfg(target_os = "macos")]
    std::thread::spawn(|| {
        services::daemon::prepare();
        services::updates::prepare();
    });

    react_native_gpui::run_with(config);
}

#[cfg(target_os = "linux")]
fn linux_window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    const ICON_BYTES: &[u8] = include_bytes!("../../../../desktop/assets/128x128.png");
    let decoded = image::load_from_memory_with_format(ICON_BYTES, image::ImageFormat::Png).ok()?;
    Some(std::sync::Arc::new(decoded.to_rgba8()))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::linux_window_icon;

    #[test]
    fn linux_window_icon_decodes_canonical_paseo_png() {
        let icon = linux_window_icon().expect("bundled Paseo Linux window icon should decode");
        assert_eq!(icon.dimensions(), (128, 128));
    }
}
