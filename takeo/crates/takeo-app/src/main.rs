#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;
use takeo_app::{
    app::App, instance, platform::Native, rehearsal, selftest, settings::Settings, update::Build,
};

fn main() {
    // The program also transcribes, in a process of its own: a crash there must not close the editor.
    if let Some(code) = takeo_speech::worker_main(std::env::args_os()) {
        std::process::exit(code);
    }
    // And it changes its own version, from a copy that does not have to close.
    if let Some(code) = takeo_update::worker_main(std::env::args_os(), &takeo_app::secrets::Own) {
        std::process::exit(code);
    }
    let version = Build::this().map(|b| b.version);
    if std::env::args_os().skip(1).any(|a| a == "--version") {
        return println!("Takeo {}", version.map_or("dev".into(), |v| v.to_string()));
    }
    // Shader compilers and the audio system talk a lot at this level: only ours is worth reading.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "warn,takeo_app=info,takeo_capture=info,takeo_engine=info,wgpu_hal=error".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "--self-test") {
        std::process::exit(selftest::run(options()));
    }
    if let Some(i) = args.iter().position(|a| a == "--rehearsal") {
        std::process::exit(rehearsal::run(options(), args.get(i + 1).map(PathBuf::from)));
    }
    // Full paths: the program that is already running has another current folder.
    let files: Vec<PathBuf> = args
        .iter()
        .filter(|a| !a.to_string_lossy().starts_with('-'))
        .map(|a| std::path::absolute(a).unwrap_or_else(|_| a.into()))
        .collect();
    let listener = match instance::acquire("app.ubiqx.takeo", &files) {
        Ok(instance::Instance::AlreadyRunning) => return,
        Ok(instance::Instance::Primary(l)) => Some(l),
        Err(e) => {
            tracing::warn!("single instance: {e}");
            None
        }
    };
    if version.is_some_and(|v| !takeo_update::begin(&Settings::updates_dir(), v)) {
        return;
    }
    #[cfg(target_os = "macos")]
    let documents = takeo_app::documents::listen();
    let r = eframe::run_native(
        "Takeo",
        options(),
        Box::new(move |cc| {
            let app = App::new(cc, Arc::new(Native), Settings::load())?;
            let inbox = app.inbox();
            if !files.is_empty() {
                let _ = inbox.send(files);
            }
            let ctx = cc.egui_ctx.clone();
            let open = move |files| {
                let _ = inbox.send(files);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            };
            #[cfg(target_os = "macos")]
            {
                takeo_app::quit::ask_before(&cc.egui_ctx, app.unfinished());
                let open = open.clone();
                std::thread::spawn(move || documents.into_iter().for_each(open));
            }
            if let Some(l) = listener {
                instance::listen(l, open);
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = r {
        tracing::error!("{e}");
        // The only window that does not need the graphics card, which is what usually failed.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Takeo")
            .set_description(takeo_app::app::cannot_start(&takeo_app::said::said(&e)))
            .show();
        std::process::exit(1);
    }
}

fn options() -> eframe::NativeOptions {
    // eframe fills the display in.
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    #[cfg(windows)]
    {
        // Always present, and the one that shares textures with the capture and the video decoder.
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
        // The default has no transparency: the windows of the recorder would have black corners.
        setup.instance_descriptor.backend_options.dx12.presentation_system =
            wgpu::Dx12SwapchainKind::DxgiFromVisual;
    }
    let base = setup.device_descriptor.clone();
    setup.device_descriptor = Arc::new(move |a| {
        let mut d = base(a);
        d.label = Some("takeo");
        // Only when the adapter has them: the renderer works without.
        d.required_features |=
            a.features() & (wgpu::Features::TEXTURE_FORMAT_NV12 | wgpu::Features::TIMESTAMP_QUERY);
        d
    });
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Takeo")
            .with_app_id("app.ubiqx.takeo")
            .with_icon(icon())
            .with_inner_size([1360.0, 840.0])
            .with_min_inner_size([960.0, 600.0])
            .with_drag_and_drop(true)
            // Of the first window, eframe takes the kind of surface of all of them: with an opaque one the countdown
            // and the pen would hide the screen behind black.
            .with_transparent(true),
        // The first window itself paints all that it covers.
        window_builder: Some(Box::new(|b| b.with_transparent(false))),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup.into(),
            // One frame less between the hand and the line it draws.
            surface: egui_wgpu::SurfaceConfig::LOW_LATENCY,
            ..Default::default()
        },
        dithering: false,
        centered: true,
        ..Default::default()
    }
}
fn icon() -> egui::IconData {
    let png = include_bytes!("../../../assets/brand/mark-on-dark.png");
    eframe::icon_data::from_png_bytes(png)
        .inspect_err(|e| tracing::warn!("icon: {e}"))
        .unwrap_or_default()
}
