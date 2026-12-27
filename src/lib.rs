pub mod config;
pub mod engine;
pub mod firmware;
pub mod hid;
mod instance;
pub mod karabiner;
pub mod native;
pub mod packets;
mod ui;

#[cfg(feature = "ui-test")]
use anyhow::Context as _;
use anyhow::Result;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

actions!(studio, [Quit, ShowStudio]);

#[cfg(feature = "ui-test")]
static UI_TEST_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct StudioApp {
    view: Entity<ui::Studio>,
    window: AnyWindowHandle,
    _tray: Option<native::Tray>,
    instance: Option<instance::InstanceGuard>,
    _lifecycle: Option<Task<()>>,
}
impl Global for StudioApp {}

fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1180.), px(820.)),
            cx,
        ))),
        window_min_size: Some(size(px(920.), px(680.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Tactpair".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub(crate) fn show_studio(cx: &mut App) {
    let Some(app) = cx.try_global::<StudioApp>() else {
        return;
    };
    let view = app.view.clone();
    let handle = app.window;
    if handle
        .update(cx, |_, window, _| window.activate_window())
        .is_err()
        && let Ok((window, _)) = open_window(window_options(cx), cx, move |_, _| view)
    {
        cx.global_mut::<StudioApp>().window = window;
    }
    cx.activate(true);
}

pub fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("Tactpair {} - Rust + GPUI", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !cfg!(feature = "preview-only") && args.iter().any(|a| a == "--check-hardware") {
        return check_hardware();
    }
    let sample = args.iter().any(|arg| arg == "--preview");
    let inspect = !sample
        && (cfg!(feature = "device-preview") || args.iter().any(|a| a == "--device-preview"));
    let preview = cfg!(feature = "preview-only") || sample || inspect;
    anyhow::ensure!(
        sample || !args.iter().any(|a| a == "--snapshot-ui"),
        "Use --preview for UI snapshots"
    );
    #[cfg(feature = "ui-test")]
    let snapshots = args
        .iter()
        .position(|a| a == "--snapshot-ui")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from);
    let home = native::home()?;
    let instance = if preview {
        None
    } else {
        match instance::acquire(&home.join("Library/Application Support/org.tactpair.studio"))? {
            instance::Admission::Primary(guard) => Some(guard),
            instance::Admission::Existing => return Ok(()),
        }
    };
    let app = application().with_assets(assets::AllAssets);
    app.on_reopen(show_studio);
    app.run(move |cx| {
        init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_action(|_: &ShowStudio, cx| show_studio(cx));
        ui::install_navigation(cx);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([
            Menu {
                name: "Tactpair".into(),
                disabled: false,
                items: vec![
                    MenuItem::action("Open Tactpair", ShowStudio),
                    MenuItem::separator(),
                    MenuItem::action("Quit Tactpair", Quit),
                ],
            },
            ui::navigation_menu(),
        ]);
        let handle = if inspect {
            engine::EngineHandle::device_preview(home)
        } else {
            engine::EngineHandle::start(home, preview)
        };
        let (window, view) = open_window(window_options(cx), cx, move |window, cx| {
            cx.new(|cx| ui::Studio::new(handle, window, cx))
        })
        .expect("Open studio window");
        cx.set_global(StudioApp {
            view,
            window,
            _tray: if preview { None } else { native::Tray::new() },
            instance,
            _lifecycle: None,
        });
        let lifecycle = cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
                cx.update(|cx| {
                    let reopen = cx
                        .global::<StudioApp>()
                        .instance
                        .as_ref()
                        .is_some_and(|guard| guard.take_show_request().unwrap_or(false));
                    match native::tray_command() {
                        2 => cx.quit(),
                        1 => cx.defer(show_studio),
                        _ if reopen => cx.defer(show_studio),
                        _ => {}
                    }
                });
            }
        });
        cx.global_mut::<StudioApp>()._lifecycle = Some(lifecycle);
        cx.activate(true);
        #[cfg(feature = "ui-test")]
        if let Some(directory) = snapshots {
            capture_ui(directory, cx);
        }
    });
    #[cfg(feature = "ui-test")]
    anyhow::ensure!(
        !UI_TEST_FAILED.load(std::sync::atomic::Ordering::Relaxed),
        "GPUI validation failed"
    );
    Ok(())
}

fn check_hardware() -> Result<()> {
    let interfaces = hid::enumerate()?;
    let mouse = if hid::preferred_mouse_interface(&interfaces).is_some() {
        Some(
            std::thread::spawn(hid::read_mouse)
                .join()
                .map_err(|_| anyhow::anyhow!("Mouse reader failed"))?,
        )
    } else {
        None
    };
    let mouse_failed = mouse.as_ref().is_some_and(|result| result.is_err());
    let store = config::Store::load(&native::home()?)?;
    let value = serde_json::json!({"version":env!("CARGO_PKG_VERSION"),"backend":"Rust / IOKit","login":native::login_status().title(),
        "interfaces":interfaces.iter().filter(|i|(i.vendor_id==13159&&i.product_id==20517)||i.vendor_id==9610).map(|i|serde_json::json!({"product":i.product,"vendor_id":i.vendor_id,"product_id":i.product_id,"usage_page":i.usage_page,"usage":i.usage,"input_size":i.input_size,"output_size":i.output_size,"feature_size":i.feature_size,"registry_id":i.registry_id,"transport":i.transport})).collect::<Vec<_>>(),
        "mouse":mouse.map(|result|match result {Ok(m)=>serde_json::json!({"active_profile":m.active_profile,"debounce_ms":m.debounce_ms,"battery_percent":m.battery_percent,"firmware":m.firmware}),Err(e)=>serde_json::json!({"error":format!("{e:#}")})}),
        "automatic":store.state.automatic,"keyboard_driver":native::keyboard_driver_status().title(),"migration_read_only":true});
    println!("{}", serde_json::to_string_pretty(&value)?);
    anyhow::ensure!(
        !mouse_failed,
        "Connected mouse could not be read; see the JSON error above"
    );
    Ok(())
}

#[cfg(feature = "ui-test")]
fn capture_ui(directory: std::path::PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        let result: Result<()> = async {
            std::fs::create_dir_all(&directory)?;
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            for (label, width, height) in [
                ("minimum", 920., 680.),
                ("compact", 960., 720.),
                ("desktop", 1280., 900.),
            ] {
                for page in ui::Page::ALL {
                    cx.update(|cx| {
                        let app = cx.global::<StudioApp>();
                        let view = app.view.clone();
                        let window = app.window;
                        view.update(cx, |view, cx| {
                            view.navigate(page, cx);
                        });
                        window.update(cx, |_, window, _| {
                            window.resize(size(px(width), px(height)))
                        })
                    })?;
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(350))
                        .await;
                    let path =
                        directory.join(format!("{label}-{}.png", page.title().to_lowercase()));
                    cx.update(|cx| {
                        cx.global::<StudioApp>().window.update(cx, |_, window, _| {
                            let image = window.render_to_image()?;
                            let text_pixels = image
                                .pixels()
                                .filter(|p| p[0] > 150 && p[1] > 150 && p[2] > 150)
                                .count();
                            anyhow::ensure!(
                                image.width() > 800 && image.height() > 600 && text_pixels > 1000,
                                "Blank or incorrectly sized GPUI frame"
                            );
                            image.save(&path).context("Save the rendered GPUI scene")
                        })
                    })??;
                }
            }
            if cx
                .update(|cx| cx.global::<StudioApp>().view.read(cx).test_state()["preview"] == true)
            {
                let results = smoke_ui(cx, &directory).await?;
                std::fs::write(
                    directory.join("interaction-results.json"),
                    serde_json::to_vec_pretty(&results)?,
                )?;
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => println!("GPUI snapshots saved"),
            Err(e) => {
                UI_TEST_FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
                eprintln!("GPUI snapshot failure: {e:#}");
            }
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

#[cfg(feature = "ui-test")]
fn test_state(cx: &mut AsyncApp) -> serde_json::Value {
    cx.update(|cx| cx.global::<StudioApp>().view.read(cx).test_state())
}

#[cfg(feature = "ui-test")]
fn click_test(id: &str, cx: &mut AsyncApp) -> Result<()> {
    use gpui_kit::test::TestWindowExt;
    cx.update(|cx| {
        cx.global::<StudioApp>()
            .window
            .update(cx, |_, window, cx| window.click(id.to_owned(), cx))
    })
}

#[cfg(feature = "ui-test")]
async fn settle_test(cx: &mut AsyncApp) -> Result<()> {
    for _ in 0..20 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(100))
            .await;
        if test_state(cx)["busy"] == false {
            return Ok(());
        }
    }
    anyhow::bail!("The GUI action did not complete within two seconds");
}

#[cfg(feature = "ui-test")]
fn press_test(key: &str, cx: &mut AsyncApp) -> Result<()> {
    use gpui_kit::test::TestWindowExt;
    cx.update(|cx| {
        cx.global::<StudioApp>()
            .window
            .update(cx, |_, window, cx| window.press(key, cx))
    })
}

#[cfg(feature = "ui-test")]
fn capture_interaction(path: std::path::PathBuf, cx: &mut AsyncApp) -> Result<()> {
    use gpui_kit::test::TestWindowExt;
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.render_to_image()?.save(path)?;
            Ok::<_, anyhow::Error>(())
        })
    })?
}

#[cfg(feature = "ui-test")]
async fn smoke_ui(cx: &mut AsyncApp, directory: &std::path::Path) -> Result<serde_json::Value> {
    use gpui_kit::test::TestWindowExt;
    let mut passed = vec![];
    press_test("cmd-7", cx)?;
    anyhow::ensure!(
        test_state(cx)["page"] == "Firmware",
        "Cmd-7 must open Firmware"
    );
    click_test("check-kb-release", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["available_firmware"] == "3.28",
        "Simulated KB65HE release missing"
    );
    click_test("recheck-fw", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["mouse_fw"] == "0.3.8.1",
        "Simulated mouse firmware changed"
    );
    capture_interaction(directory.join("firmware-result.png"), cx)?;
    passed.push("Firmware navigation, sample release lookup and mouse version readback");
    press_test("cmd-1", cx)?;
    anyhow::ensure!(
        test_state(cx)["page"] == "Devices",
        "Cmd-1 must open Devices"
    );
    click_test("edit-Endgame Gear", cx)?;
    click_test("key-left-alt", cx)?;
    anyhow::ensure!(
        test_state(cx)["keyboard_pending"] == true && test_state(cx)["draft_left_alt"] == false,
        "Keycap edit"
    );
    click_test("key-left-alt", cx)?;
    anyhow::ensure!(test_state(cx)["keyboard_pending"] == false, "Keycap revert");
    click_test("keyboard-pc", cx)?;
    anyhow::ensure!(test_state(cx)["draft_left_alt"] == false, "PC preset");
    capture_interaction(directory.join("draft-keyboard.png"), cx)?;
    click_test("keyboard-mac", cx)?;
    anyhow::ensure!(test_state(cx)["keyboard_pending"] == false, "Mac preset");
    passed.push("Command-1, keyboard card, editable keycaps and both keyboard presets");
    press_test("cmd-3", cx)?;
    anyhow::ensure!(test_state(cx)["page"] == "Mouse", "Cmd-3 must open Mouse");
    click_test("map-back", cx)?;
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let item = base::test_support::snapshots(window)
                .into_iter()
                .find(|item| item.label() == Some("Copy"))
                .expect("Copy action");
            window
                .within("popup-menu")
                .click(item.path().last().unwrap().clone(), cx);
        })
    })?;
    anyhow::ensure!(
        test_state(cx)["draft_back"] == "copy",
        "Diagram did not change Back"
    );
    click_test("revert-mouse", cx)?;
    anyhow::ensure!(
        test_state(cx)["mouse_pending"] == false,
        "Discard changed the saved mouse"
    );
    click_test("mouse-preset-spaces", cx)?;
    anyhow::ensure!(
        test_state(cx)["draft_back"] == "desktopLeft",
        "Spaces preset"
    );
    capture_interaction(directory.join("draft-mouse.png"), cx)?;
    passed.push("Mouse hotspot menu changes only Back, discard and Spaces preset");
    click_test("nav-Profiles", cx)?;
    click_test("layout-name", cx)?;
    cx.update(|cx| {
        cx.global::<StudioApp>()
            .window
            .update(cx, |_, window, cx| window.input("Desk", cx))
    })?;
    click_test("save-layout", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["layouts"] == 1 && test_state(cx)["mouse_pending"] == true,
        "Save layout without applying it"
    );
    click_test("nav-Mouse", cx)?;
    click_test("revert-mouse", cx)?;
    click_test("nav-Profiles", cx)?;
    click_test("load-layout-0", cx)?;
    anyhow::ensure!(
        test_state(cx)["draft_back"] == "desktopLeft" && test_state(cx)["mouse_active"] == false,
        "Load changes draft only"
    );
    capture_interaction(directory.join("loaded-profile.png"), cx)?;
    click_test("undo-load", cx)?;
    anyhow::ensure!(test_state(cx)["mouse_pending"] == false, "Undo load failed");
    click_test("load-layout-0", cx)?;
    click_test("activate-native", cx)?;
    anyhow::ensure!(
        test_state(cx)["confirming"] == true && test_state(cx)["mouse_active"] == false,
        "Review required"
    );
    capture_interaction(directory.join("review-profile.png"), cx)?;
    click_test("cancel-profile", cx)?;
    anyhow::ensure!(
        test_state(cx)["mouse_active"] == false,
        "Cancel must not apply"
    );
    click_test("activate-native", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["mouse_pending"] == false && test_state(cx)["mouse_active"] == true,
        "Joint apply failed"
    );
    passed.push("Named layout save, load, undo, cancel and reviewed joint apply");
    click_test("delete-layout-0", cx)?;
    click_test("cancel-profile", cx)?;
    anyhow::ensure!(
        test_state(cx)["layouts"] == 1,
        "Cancel must preserve layout"
    );
    click_test("delete-layout-0", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["layouts"] == 0 && test_state(cx)["mouse_active"] == true,
        "Delete must preserve active mappings"
    );
    passed.push("Cancel deletion and confirm removal of saved copy only");
    click_test("remove-managed", cx)?;
    click_test("cancel-profile", cx)?;
    anyhow::ensure!(
        test_state(cx)["keyboard_active"] == true,
        "Cancelling managed removal changed mappings"
    );
    click_test("toggle-community", cx)?;
    click_test("keychron-k6-shortcuts", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["community"] == "K6 Shortcuts" && test_state(cx)["keyboard_active"] == false,
        "Community simulation failed"
    );
    click_test("nav-Settings", cx)?;
    capture_interaction(directory.join("community-settings.png"), cx)?;
    click_test("review-profiles", cx)?;
    anyhow::ensure!(
        test_state(cx)["page"] == "Profiles" && test_state(cx)["community"] == "K6 Shortcuts",
        "Settings must not replace community mappings"
    );
    click_test("activate-native", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["community"].is_null() && test_state(cx)["keyboard_active"] == true,
        "Reviewed native restore failed"
    );
    passed.push(
        "Remove cancellation, community activation, protected Settings and reviewed native return",
    );
    click_test("nav-Mouse", cx)?;
    click_test("mouse-preset-default", cx)?;
    click_test("apply-mouse", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["mouse_pending"] == false && test_state(cx)["mouse_active"] == false,
        "Mouse apply"
    );
    passed.push("Mouse preset reset commits through preview transport");
    click_test("nav-Profiles", cx)?;
    click_test("keychron-k6-shortcuts", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    click_test("remove-managed", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    let state = test_state(cx);
    anyhow::ensure!(
        state["community"].is_null()
            && state["automatic"] == false
            && state["keyboard_active"] == false
            && state["mouse_active"] == false,
        "Removing community mappings left a profile active"
    );
    click_test("activate-native", cx)?;
    click_test("confirm-profile", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["automatic"] == true && test_state(cx)["keyboard_active"] == true,
        "Restore after removal"
    );
    passed.push("Community removal clears the active indicator until explicit restore");
    click_test("nav-Keyboard", cx)?;
    click_test("left-alt", cx)?;
    anyhow::ensure!(
        test_state(cx)["keyboard_pending"] == true && test_state(cx)["applied_left_alt"] == true,
        "Checkbox must edit the draft without applying it"
    );
    passed.push("keyboard checkbox edits draft only");
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.scroll(
                "workspace-scroll",
                ScrollDelta::Pixels(point(px(0.), px(-500.))),
                cx,
            )
        })
    })?;
    click_test("apply-keyboard", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["keyboard_pending"] == false && test_state(cx)["applied_left_alt"] == false,
        "Apply keyboard failed"
    );
    passed.push("keyboard Apply commits through worker and completes");
    click_test("nav-Mouse", cx)?;
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.scroll(
                "workspace-scroll",
                ScrollDelta::Pixels(point(px(0.), px(-500.))),
                cx,
            )
        })
    })?;
    click_test("debounce-minus", cx)?;
    anyhow::ensure!(
        test_state(cx)["debounce_draft"] == 9 && test_state(cx)["debounce_device"] == 10,
        "Debounce draft and device value must be separate"
    );
    click_test("apply-debounce", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["debounce_device"] == 9,
        "Preview debounce Apply did not update the device model"
    );
    passed.push("debounce stepper and Apply dispatch (preview transport)");
    click_test("debounce-plus", cx)?;
    click_test("apply-debounce", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["debounce_device"] == 10,
        "Debounce roundtrip did not restore the original value"
    );
    passed.push("debounce preview roundtrip restores 10 ms");
    click_test("nav-Lighting", cx)?;
    let initial = test_state(cx)["brightness"].clone();
    click_test("brightness-plus", cx)?;
    click_test("swatch-1", cx)?;
    anyhow::ensure!(
        test_state(cx)["brightness"] != initial && test_state(cx)["lighting_pending"] == true,
        "Color controls must edit a lighting draft"
    );
    capture_interaction(directory.join("draft-lighting.png"), cx)?;
    click_test("discard-lighting", cx)?;
    anyhow::ensure!(
        test_state(cx)["brightness"] == initial && test_state(cx)["lighting_pending"] == false,
        "Discard should restore saved color and brightness"
    );
    passed.push("Lighting stepper, swatch, pending state and discard");
    click_test("lighting-effect", cx)?;
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let item = base::test_support::snapshots(window)
                .into_iter()
                .find(|item| item.label() == Some("Spectrum"))
                .expect("Spectrum menu item");
            window
                .within("popup-menu")
                .click(item.path().last().unwrap().clone(), cx);
        })
    })?;
    anyhow::ensure!(
        test_state(cx)["lighting_mode"] == "spectrum",
        "Lighting dropdown did not select Spectrum"
    );
    passed.push("lighting effect menu selects Spectrum through actual hit testing");
    let before = test_state(cx)["brightness"].clone();
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let track = window.find("slider-bar-container").bounds();
            window.drag(
                track.center(),
                point(track.left() + track.size.width * 0.3, track.center().y),
                cx,
            );
        })
    })?;
    anyhow::ensure!(
        test_state(cx)["brightness"] != before,
        "Brightness slider did not update"
    );
    passed.push("brightness slider responds to pointer drag");
    click_test("speed-plus", cx)?;
    click_test("save-lighting-draft", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["lighting_pending"] == false
            && test_state(cx)["lighting_mode"] == "spectrum",
        "Lighting Save draft failed"
    );
    passed.push("lighting timing control and local Save draft dispatch");
    click_test("lighting-effect", cx)?;
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.press("down", cx);
            window.press("enter", cx);
        })
    })?;
    anyhow::ensure!(
        test_state(cx)["lighting_mode"] != "spectrum",
        "Keyboard navigation did not select another effect"
    );
    passed.push("lighting effect dropdown opens and accepts keyboard navigation");
    click_test("nav-Diagnostics", cx)?;
    click_test("input-test", cx)?;
    cx.update(|cx| {
        cx.global::<StudioApp>()
            .window
            .update(cx, |_, window, cx| window.press("cmd-c", cx))
    })?;
    anyhow::ensure!(
        test_state(cx)["shortcut"] == "Command + C received",
        "Focused input test did not receive Command+C"
    );
    passed.push("focused input test receives Command+C without a global listener");
    anyhow::ensure!(test_state(cx)["checks"] == 2, "Click and Command checks");
    cx.update(|cx| {
        cx.global::<StudioApp>().window.update(cx, |_, window, cx| {
            window.scroll(
                "input-test",
                ScrollDelta::Pixels(point(px(0.), px(-15.))),
                cx,
            )
        })
    })?;
    anyhow::ensure!(test_state(cx)["checks"] == 3, "Scroll check");
    capture_interaction(directory.join("focused-input.png"), cx)?;
    press_test("escape", cx)?;
    press_test("a", cx)?;
    anyhow::ensure!(
        test_state(cx)["keys"] == 1,
        "Keys must not be recorded after Escape"
    );
    passed.push("Focused scroll, three checklist signals and Escape releases focus");
    click_test("clear-test", cx)?;
    anyhow::ensure!(
        test_state(cx)["keys"] == 0
            && test_state(cx)["clicks"] == 0
            && test_state(cx)["checks"] == 0,
        "Clear test failed"
    );
    passed.push("input test clearing");
    click_test("nav-Settings", cx)?;
    click_test("automatic-toggle", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["automatic"] == false,
        "Automatic layout toggle did not pause"
    );
    click_test("automatic-toggle", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["automatic"] == true,
        "Automatic layout toggle did not resume"
    );
    passed.push("automatic layout toggle roundtrip");
    click_test("login-toggle", cx)?;
    settle_test(cx).await?;
    anyhow::ensure!(
        test_state(cx)["login"] == "Disabled",
        "Login toggle did not change the preview state"
    );
    click_test("login-toggle", cx)?;
    settle_test(cx).await?;
    passed.push("login toggle dispatch without real registration writes in preview");
    cx.update(|cx| {
        cx.global::<StudioApp>()
            .window
            .update(cx, |_, window, _| window.remove_window())
    })?;
    cx.background_executor()
        .timer(std::time::Duration::from_millis(200))
        .await;
    cx.update(show_studio);
    cx.background_executor()
        .timer(std::time::Duration::from_millis(200))
        .await;
    click_test("nav-Devices", cx)?;
    passed.push("window close and reopen preserves background service and state");
    for _ in 0..20 {
        cx.update(|cx| {
            cx.global::<StudioApp>()
                .window
                .update(cx, |_, window, _| window.remove_window())
        })?;
        cx.background_executor()
            .timer(std::time::Duration::from_millis(40))
            .await;
        cx.update(show_studio);
        cx.background_executor()
            .timer(std::time::Duration::from_millis(80))
            .await;
        cx.update(|cx| {
            cx.global::<StudioApp>().window.update(cx, |_, window, _| {
                let frame = window.render_to_image()?;
                anyhow::ensure!(
                    frame
                        .pixels()
                        .filter(|p| p[0] > 150 && p[1] > 150 && p[2] > 150)
                        .count()
                        > 1000,
                    "Reopened window has no rendered content"
                );
                Ok::<_, anyhow::Error>(())
            })
        })??;
    }
    passed.push("20 close/reopen cycles retain the view and render visible content");
    cx.update(|cx| {
        let view = cx.global::<StudioApp>().view.clone();
        view.update(cx, |view, _| view.test_age_pending_command(false));
    });
    cx.background_executor()
        .timer(std::time::Duration::from_millis(300))
        .await;
    anyhow::ensure!(
        test_state(cx)["service_failed"] == true && test_state(cx)["busy"] == false,
        "Overdue service did not fail closed"
    );
    click_test("refresh", cx)?;
    anyhow::ensure!(
        test_state(cx)["busy"] == false,
        "Overdue service accepted another command"
    );
    passed.push("30-second watchdog exits busy state and blocks further commands");
    cx.update(|cx| {
        let view = cx.global::<StudioApp>().view.clone();
        view.update(cx, |view, _| view.test_age_pending_command(true));
    });
    cx.update(|cx| {
        let view = cx.global::<StudioApp>().view.clone();
        view.update(cx, |view, _| view.test_disconnect_service());
    });
    cx.background_executor()
        .timer(std::time::Duration::from_millis(300))
        .await;
    anyhow::ensure!(
        test_state(cx)["service_failed"] == true && test_state(cx)["busy"] == false,
        "Idle service failure was not surfaced"
    );
    click_test("refresh", cx)?;
    anyhow::ensure!(
        test_state(cx)["busy"] == false
            && test_state(cx)["error"]
                .as_str()
                .is_some_and(|message| message.contains("Device service stopped")),
        "Stopped service left a pending action"
    );
    passed.push("idle service disconnection is visible and cannot leave an action busy");
    Ok(
        serde_json::json!({"passed":passed,"final_state":test_state(cx),"physical_hardware_test":false,"preview_writes_only":true}),
    )
}
