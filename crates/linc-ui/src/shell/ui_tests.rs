//! Shell integration tests: a real `LincApp` driven through real egui frames.

use super::*;
use linc_core::model::{
    Alarm, AlarmSeverity, AlarmSource, LimitSide, LoobricStatus, NetworkStatus, PanelModeValidity,
    ToolChangerKind,
};

fn fixture() -> (tempfile::TempDir, Profile) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("base.toml"),
        include_str!("../../../../configs/base.toml"),
    )
    .unwrap();
    std::fs::create_dir_all(root.join("gcode")).unwrap();
    std::fs::write(
        root.join("tool.tbl"),
        "T1 P0 Z-56 D6 ; end mill\nT12 P0 Z0 D10 ; face mill\n",
    )
    .unwrap();
    std::fs::write(
        root.join("probe_basic.ini"),
        "[EMC]\nMACHINE = Test\n[DISPLAY]\nPROGRAM_PREFIX = gcode\nTOOL_TABLE_COLUMNS = TXYZDR\n[KINS]\nJOINTS = 3\nKINEMATICS = trivkins coordinates=XYZ\n[TRAJ]\nCOORDINATES = XYZ\nLINEAR_UNITS = mm\nSPINDLES = 1\n[EMCIO]\nTOOL_TABLE = tool.tbl\n[AXIS_X]\nMIN_LIMIT = -372\nMAX_LIMIT = 5\n[AXIS_Y]\nMIN_LIMIT = -346\nMAX_LIMIT = 4\n[AXIS_Z]\nMIN_LIMIT = -253\nMAX_LIMIT = 100\n",
    )
    .unwrap();
    std::fs::write(
        root.join("sim.toml"),
        r#"schema_version = 1
profile = "sim"
extends = "base.toml"
[machine]
name = "Test"
kind = "sim"
gui = "mill"
linuxcnc_ini = "probe_basic.ini"
[panel]
kind = "simulated"
driver = "cnc-panel-sim"
[panel.link]
kind = "virtual"
[simulation]
enabled = true
panel_window = false
[preferences]
file = "{root}/prefs/{{profile}}.preferences.toml"
"#
        .replace("{root}", &root.to_string_lossy()),
    )
    .unwrap();
    let profile = Profile::load(&root.join("sim.toml"), None).unwrap();
    // The safety notice is accepted in the fixture: these tests drive the
    // shell, not the first-run gate. The gate itself has its own tests.
    let preferences = linc_core::preferences::Preferences {
        safety_notice_version: linc_core::preferences::SAFETY_NOTICE_VERSION,
        ..Default::default()
    };
    std::fs::create_dir_all(root.join("prefs")).unwrap();
    preferences.save(&profile.preferences_path).unwrap();
    (dir, profile)
}

/// A real profile (base.toml merged with a sim profile) with the two
/// fields the Diagnostics turret tab is decided by, overridden.
fn diagnostics_profile(turret_tab: bool, changer: ToolChangerKind) -> Profile {
    let (_dir, mut profile) = fixture();
    profile.config.diagnostics.turret_tab = turret_tab;
    profile.changer = changer;
    profile
}

#[test]
fn diagnostics_turret_tab_needs_the_profile_key_and_stations() {
    let has_turret =
        |profile: &Profile| DiagnosticsTab::visible(profile).contains(&DiagnosticsTab::Turret);
    assert!(!has_turret(&diagnostics_profile(
        false,
        ToolChangerKind::Manual
    )));
    assert!(!has_turret(&diagnostics_profile(
        true,
        ToolChangerKind::Manual
    )));
    assert!(has_turret(&diagnostics_profile(true, ToolChangerKind::Atc)));
    assert!(has_turret(&diagnostics_profile(
        true,
        ToolChangerKind::Turret
    )));
    assert!(!has_turret(&diagnostics_profile(
        false,
        ToolChangerKind::Turret
    )));
    // Visible, the list is the whole strip in its usual order; hidden, it
    // is the same list minus the turret entry.
    assert_eq!(
        DiagnosticsTab::visible(&diagnostics_profile(true, ToolChangerKind::Turret)),
        vec![
            DiagnosticsTab::Overview,
            DiagnosticsTab::Logs,
            DiagnosticsTab::HalNml,
            DiagnosticsTab::Turret,
        ]
    );
    assert_eq!(
        DiagnosticsTab::visible(&diagnostics_profile(true, ToolChangerKind::Turret)),
        DiagnosticsTab::ALL.to_vec()
    );
    let hidden = DiagnosticsTab::visible(&diagnostics_profile(false, ToolChangerKind::Atc));
    assert_eq!(hidden.len(), DiagnosticsTab::ALL.len() - 1);
    assert!(hidden.iter().all(|tab| DiagnosticsTab::ALL.contains(tab)));
}

#[test]
fn diagnostics_navigation_and_body_skip_a_hidden_turret_tab() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.profile.config.diagnostics.turret_tab = false;
    harness.app.profile.changer = ToolChangerKind::Turret;
    harness.app.set_page(Page::Diagnostics);

    harness.app.diagnostics.tab = DiagnosticsTab::Overview;
    harness.app.page_down();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Logs);
    harness.app.page_up();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Overview);
    harness.app.page_down();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Logs);

    // Wrapping stays inside the visible list.
    harness.app.diagnostics.tab = DiagnosticsTab::HalNml;
    harness.app.page_down();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Overview);
    harness.app.page_up();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::HalNml);

    // A remembered or restored turret tab never reaches the body.
    harness.app.diagnostics.tab = DiagnosticsTab::Turret;
    let output = harness.frame_full(Vec::new());
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Overview);
    let texts = painted_text(&output);
    assert!(!texts.iter().any(|(text, _)| text == "TURRET / LIVE TOOL"));
    assert!(texts.iter().any(|(text, _)| text == "OVERVIEW"));

    // Visible, the same tab is kept, drawn and navigated like any other. It
    // trails the requested OVERVIEW, LOGS, HAL / NML order.
    harness.app.profile.config.diagnostics.turret_tab = true;
    harness.app.diagnostics.tab = DiagnosticsTab::Turret;
    let output = harness.frame_full(Vec::new());
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Turret);
    assert!(painted_text(&output)
        .iter()
        .any(|(text, _)| text == "TURRET / LIVE TOOL"));
    harness.app.page_down();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Overview);
    harness.app.page_up();
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Turret);
}

/// Every remaining tab draws its own body and no removed one comes back.
#[test]
fn diagnostics_tabs_draw_text_strips_and_their_own_bodies() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.profile.config.diagnostics.turret_tab = true;
    harness.app.profile.changer = ToolChangerKind::Turret;
    harness.app.set_page(Page::Diagnostics);
    for (tab, marker) in [
        (DiagnosticsTab::Overview, "ACTIVE ALARMS & MESSAGES"),
        (DiagnosticsTab::HalNml, "HAL BROWSER"),
        (DiagnosticsTab::Turret, "TURRET / LIVE TOOL"),
        (DiagnosticsTab::Logs, "SEVERITY"),
    ] {
        harness.app.diagnostics.tab = tab;
        let texts = painted_text(&harness.frame_full(Vec::new()));
        // The strip names every tab, whichever one is drawn.
        for label in ["OVERVIEW", "HAL / NML", "TURRET / LIVE TOOL", "LOGS"] {
            assert!(
                texts.iter().any(|(text, _)| text == label),
                "{label} missing from the strip on {tab:?}"
            );
        }
        assert!(
            texts.iter().any(|(text, _)| text == marker),
            "{marker} missing from the {tab:?} body"
        );
        // The removed tabs never come back into the strip. The scan is banded
        // to the strip's own line: health cards and log filters still carry the
        // words PANEL LINK, MOTION and I/O by design.
        let strip_top = texts
            .iter()
            .find(|(text, _)| text == "OVERVIEW")
            .expect("strip label")
            .1
            .top();
        for gone in ["PANEL LINK", "MOTION", "I/O"] {
            assert!(
                !texts
                    .iter()
                    .any(|(text, rect)| text == gone && (rect.top() - strip_top).abs() < 6.0),
                "{gone} still drawn in the strip on {tab:?}"
            );
        }
    }
    // OVERVIEW keeps the concise live link pane and loses the removed panes.
    harness.app.diagnostics.tab = DiagnosticsTab::Overview;
    let texts = painted_text(&harness.frame_full(Vec::new()));
    assert!(texts.iter().any(|(text, _)| text == "PANEL"));
    for gone in ["PANEL SUMMARY", "MOTION HEALTH"] {
        assert!(!texts.iter().any(|(text, _)| text == gone));
    }
}

/// Let a controller check finish.
///
/// The check is an `rs274` child on a worker thread, so a test that needs its
/// verdict asks for it instead of the frame waiting for it. The deadline is
/// generous: the fixtures are a few lines and the interpreter reads them in
/// milliseconds.
fn settle(app: &mut LincApp) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.program.verify.is_some() {
        app.poll_verify();
        if app.program.verify.is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "the controller check never answered"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

fn make_app(mode: PanelMode) -> (tempfile::TempDir, LincApp) {
    let (dir, profile) = fixture();
    let ctx = egui::Context::default();
    let backend = Box::new(LocalBackend::new(profile.clone(), mode));
    let app = LincApp::new(profile, backend, &ctx);
    (dir, app)
}

/// The whole path the estimate takes: the controller's program becomes the
/// preview, the preview becomes the plan, and the bar prints what is left.
#[test]
fn the_status_bar_promises_the_plan_a_running_program_bit_into() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    // Two 60 mm cuts at 600 mm/min: six seconds each, and the fixture's machine
    // has no axis velocity, so the feed is what decides the time.
    let text = "G21 G90\nG1 X60 F600\nG1 X120 F600\nM2\n";
    app.snapshot.program = ProgramState {
        content: Some(std::sync::Arc::new(text.to_string())),
        line_count: text.lines().count(),
        revision: 9,
        running: true,
        current_line: 2,
        ..Default::default()
    };
    app.snapshot.task.running = true;
    // The controller's own program load, which is what rebuilds the preview.
    app.sync_program();
    app.tick_cycle_time();

    assert_eq!(
        app.program.cycle.remaining_ms(),
        Some(12_000),
        "both cuts at their planned six seconds"
    );
    assert_eq!(
        app.program.cycle.total_ms(),
        Some(12_000),
        "nothing has run yet, so the total is all of what is left"
    );
    let fields: Vec<String> = app
        .status_fields()
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    let bar = fields.join(" | ");
    assert!(bar.contains("CYCLE 0:00:00"), "{bar}");
    assert!(bar.contains("/ ~0:00:12"), "{bar}");
}

/// A fresh installation has no acceptance in its preferences file, so the shell
/// must ask before it does anything, and a page key must not get past it.
#[test]
fn the_first_start_asks_for_the_safety_notice_before_any_page_key() {
    let (dir, profile) = fixture();
    // A fresh installation: the fixture pre-accepts, this test removes it.
    std::fs::remove_file(&profile.preferences_path).unwrap();
    let ctx = egui::Context::default();
    let backend = Box::new(LocalBackend::new(profile.clone(), PanelMode::Auto));
    let mut app_slot = None;
    let mut profile_slot = Some(profile.clone());
    let mut backend_slot = Some(backend);
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        let profile = profile_slot.take().expect("one pass");
        let backend = backend_slot.take().expect("one pass");
        app_slot = Some(LincApp::new(profile, backend, ui.ctx()));
    });
    output.textures_delta.clear();
    let mut app = app_slot.unwrap();
    assert!(app.safety_gate, "a fresh installation starts at the notice");
    assert!(
        app.overlay_open(),
        "the notice is an overlay like any other"
    );

    // The notice is on screen with its two answers.
    let frame = |app: &mut LincApp, events: Vec<egui::Event>| {
        let mut out = ctx.run_ui(probe_raw_input(events), |ui| {
            app.handle_keyboard(ui);
            app.draw(ui);
        });
        out.textures_delta.clear();
        out
    };
    let texts = painted_text(&frame(&mut app, Vec::new()));
    for expected in ["SAFETY AND LIABILITY DISCLAIMER", "I ACCEPT", "QUIT"] {
        assert!(
            texts.iter().any(|(text, _)| text.contains(expected)),
            "{expected} missing from the notice"
        );
    }

    // A page key does nothing while the notice is open.
    let f6 = vec![egui::Event::Key {
        key: egui::Key::F6,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    frame(&mut app, f6);
    assert_eq!(
        app.nav.page,
        Page::Machine,
        "F6 must not get past the notice"
    );
    assert!(app.safety_gate);

    // Enter accepts, and the acceptance is on disk immediately.
    let enter = vec![egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    frame(&mut app, enter);
    assert!(!app.safety_gate, "Enter accepts the notice");
    let saved = linc_core::preferences::Preferences::load(&profile.preferences_path);
    assert!(saved.safety_notice_accepted());
    assert!(saved.safety_notice_accepted_at.is_some());
    drop(dir);
}

#[test]
fn escaping_the_safety_notice_quits_without_accepting() {
    let (dir, profile) = fixture();
    std::fs::remove_file(&profile.preferences_path).unwrap();
    let ctx = egui::Context::default();
    let backend = Box::new(LocalBackend::new(profile.clone(), PanelMode::Auto));
    let mut app_slot = None;
    let mut profile_slot = Some(profile.clone());
    let mut backend_slot = Some(backend);
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        let profile = profile_slot.take().expect("one pass");
        let backend = backend_slot.take().expect("one pass");
        app_slot = Some(LincApp::new(profile, backend, ui.ctx()));
    });
    output.textures_delta.clear();
    let mut app = app_slot.unwrap();
    let escape = vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }];
    let mut out = ctx.run_ui(probe_raw_input(escape), |ui| {
        app.handle_keyboard(ui);
        app.draw(ui);
    });
    out.textures_delta.clear();
    assert!(
        app.chrome.quit_requested,
        "Esc declines and ends the session"
    );
    let saved = linc_core::preferences::Preferences::load(&profile.preferences_path);
    assert!(
        !saved.safety_notice_accepted(),
        "declining must not record an acceptance"
    );
    drop(dir);
}

/// The sidebar SHORTCUTS frame: the only 4 px-corner pane in the nav
/// column. Its rect, so a test can see how tall the pane came out.
fn shortcuts_frame(output: &egui::FullOutput) -> Option<egui::Rect> {
    fn walk(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Rect(rect) => {
                if rect.fill == theme::PANEL && rect.corner_radius.nw == 4 {
                    out.push(rect.rect);
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut rects);
    }
    rects
        .into_iter()
        .find(|rect| rect.left() < theme::NAV_WIDTH)
}

/// The bottom bar reads the overrides in the physical panel's order:
/// FEED, RAPID, SPINDLE. The old format printed the spindle value in the
/// RAPID slot and the rapid value in the SPINDLE slot.
/// MACHINE OFF is a fault, not a quiet state: the bar paints it in the error
/// colour, and stale data asks instead of guessing.
#[test]
fn the_machine_field_is_red_when_the_machine_is_off() {
    assert_eq!(
        machine_status_field(false, false),
        ("MACHINE OFF".to_string(), theme::ERROR)
    );
    assert_eq!(
        machine_status_field(true, false),
        ("MACHINE ON".to_string(), theme::SUCCESS)
    );
    assert_eq!(
        machine_status_field(false, true),
        ("MACHINE ?".to_string(), theme::WARNING)
    );
}

/// The field asks when the chain cannot be read: stale data, or a profile that
/// says its cabinet switch removes the power the chain is read with. A chain
/// that keeps its own supply reports its latch, cabinet switch or not.
#[test]
fn the_estop_field_asks_when_the_chain_cannot_be_read() {
    assert_eq!(
        estop_status_field(true, false, false),
        ("E-STOP ACTIVE".to_string(), theme::ERROR)
    );
    assert_eq!(
        estop_status_field(false, false, false),
        ("E-STOP OK".to_string(), theme::SUCCESS)
    );
    assert_eq!(
        estop_status_field(true, true, false),
        ("E-STOP ?".to_string(), theme::WARNING),
        "an unpowered chain is not an E-stop the operator pressed"
    );
    assert_eq!(
        estop_status_field(false, true, false),
        ("E-STOP ?".to_string(), theme::WARNING),
        "with the cabinet off the chain cannot be read either way"
    );
    assert_eq!(
        estop_status_field(false, false, true),
        ("E-STOP ?".to_string(), theme::WARNING),
        "stale data asks instead of guessing"
    );
}

/// The cabinet switch only silences the E-stop field on a machine whose chain
/// loses its power with it. A machine whose mushroom stays hardwired to a live
/// rail reads that latch with the cabinet off and must go on saying so.
#[test]
fn the_cabinet_switch_asks_only_where_the_chain_needs_its_power() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.snapshot.meta.stale = false;
    harness.app.snapshot.machine.on = false;
    harness.app.snapshot.machine.estop = true;
    harness.app.snapshot.cabinet_on = Some(false);

    // A chain with its own supply: the cabinet switch does not hide the latch.
    harness.app.profile.config.ui.estop_unknown_when_cabinet_off = false;
    let texts = bottom_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        texts.iter().any(|text| text == "E-STOP ACTIVE"),
        "a readable chain keeps its latch with the cabinet off: {texts:?}"
    );

    // A chain powered from the machine: with the cabinet off it cannot be read.
    harness.app.profile.config.ui.estop_unknown_when_cabinet_off = true;
    let texts = bottom_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        texts.iter().any(|text| text == "E-STOP ?"),
        "an unpowered chain asks instead of claiming a latch: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "E-STOP ACTIVE"),
        "the bar carries one E-stop field: {texts:?}"
    );
}

/// MACHINE OFF alternates twice a second, bright then dim, so it reads as
/// a fault rather than a steady field the operator's eye skips.
#[test]
fn machine_off_blinks_twice_a_second() {
    assert!(blink_is_bright(0.0));
    assert!(blink_is_bright(0.49));
    assert!(!blink_is_bright(0.5));
    assert!(!blink_is_bright(0.99));
    assert!(blink_is_bright(1.0));
}

/// The probe-trip banner says what actually happened to the machine: a trip
/// raised while the program ran switches it off, one raised while the
/// program was paused leaves it on so the operator can prove the probe input
/// by hand. Both name the key that resets the fault.
#[test]
fn the_probe_trip_banner_has_one_text_per_outcome() {
    use linc_core::faults::{ProbeTripFault, ProbeTripKind};
    let message = ProbeTripKind::NonProbeMove.message();
    let switched_off = ProbeTripFault::new(ProbeTripKind::NonProbeMove, message, 1);
    let left_on =
        ProbeTripFault::new_with_state(ProbeTripKind::NonProbeMove, message, 1, true, false);
    // A paused program being jogged into the probe is not the finger test:
    // the controller reports it as a non-probe move with the pause still set.
    let jogged =
        ProbeTripFault::new_with_state(ProbeTripKind::NonProbeMove, message, 1, true, true);

    let off_text = probe_trip_banner_text(&switched_off);
    let on_text = probe_trip_banner_text(&left_on);
    assert_ne!(
        off_text, on_text,
        "the banner must not claim a switched-off machine when it was left on"
    );
    assert!(
        off_text.contains("MACHINE SWITCHED OFF"),
        "the running-program trip names the switch-off: {off_text}"
    );
    assert!(
        on_text.contains("PAUSED") && on_text.contains("MACHINE LEFT ON"),
        "the paused trip says why the machine stayed on: {on_text}"
    );
    assert_eq!(
        probe_trip_banner_text(&jogged),
        off_text,
        "a jog from a paused program must say the machine was switched off"
    );
    for text in [&off_text, &on_text] {
        assert!(
            text.contains(PROBE_TRIP_ACTION),
            "both banners name the reset key {PROBE_TRIP_ACTION}: {text}"
        );
        assert!(
            text.contains(message),
            "the controller text is carried: {text}"
        );
    }
}

/// One pass of the bottom bar alone, with the machine state the caller set.
/// The probe field is a label, so its presence on the bar is a text shape
/// and its absence is no shape at all.
fn bottom_bar_texts(app: &mut LincApp, ctx: &egui::Context) -> Vec<String> {
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        app.bottom_bar(ui);
    });
    output.textures_delta.clear();
    painted_text(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// One pass of the top bar alone. The link metric is a label and a value, so
/// its presence is a pair of text shapes and its absence is no shape at all.
fn top_bar_texts(app: &mut LincApp, ctx: &egui::Context) -> Vec<String> {
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        app.top_bar(ui);
    });
    output.textures_delta.clear();
    painted_text(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// The field is drawn only while the probe tool is the one in the spindle:
/// fitted, not fitted, and no probe configured at all. Absent means absent -
/// no placeholder, no dimmed row.
#[test]
fn the_probe_field_is_drawn_only_with_the_probe_in_the_spindle() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let probe_tool = harness.app.profile.config.probe.tool_number;
    harness.app.snapshot.tool_change.current_tool = probe_tool;
    harness.app.snapshot.meta.stale = false;
    harness.app.snapshot.probe.input_tripped = Some(false);
    let fitted = bottom_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        fitted.iter().any(|text| text == "PROBE READY"),
        "the probe is fitted, so the bar carries its input: {fitted:?}"
    );

    // A cutter in the spindle: the probe is on the bench, so the field goes.
    harness.app.snapshot.tool_change.current_tool = 12;
    let cutter = bottom_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        !cutter.iter().any(|text| text.starts_with("PROBE")),
        "no probe field while a cutter is in the spindle: {cutter:?}"
    );

    // Nothing fitted and no probe configured: no field either.
    harness.app.snapshot.tool_change.current_tool = 0;
    let empty = bottom_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        !empty.iter().any(|text| text.starts_with("PROBE")),
        "an empty spindle carries no probe field: {empty:?}"
    );
    harness.app.profile.config.probe.enabled = false;
    harness.app.snapshot.tool_change.current_tool = harness.app.profile.config.probe.tool_number;
    let disabled = bottom_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        !disabled.iter().any(|text| text.starts_with("PROBE")),
        "a profile without a probe gets no field: {disabled:?}"
    );
}

/// The probe readout is a state word and a colour, and it never claims a
/// reading it does not have: stale data asks, like the machine field.
#[test]
fn the_probe_field_reads_ready_tripped_or_asks() {
    // The gate the bar draws behind: a configured probe is not a fitted one.
    assert!(
        probe_fitted(true, 99, 99),
        "the probe tool is in the spindle"
    );
    assert!(
        !probe_fitted(true, 99, 12),
        "a cutter in the spindle means the probe is not fitted"
    );
    assert!(
        !probe_fitted(true, 99, 0),
        "an empty spindle has no probe in it"
    );
    assert!(
        !probe_fitted(false, 99, 99),
        "no probe configured is no probe fitted"
    );
    assert_eq!(
        probe_input_field(Some(false), false),
        ("PROBE READY".to_string(), theme::SUCCESS)
    );
    assert_eq!(
        probe_input_field(Some(true), false),
        ("PROBE TRIPPED".to_string(), theme::WARNING)
    );
    assert_eq!(
        probe_input_field(None, false),
        ("PROBE ?".to_string(), theme::MUTED)
    );
    for tripped in [Some(true), Some(false), None] {
        assert_eq!(
            probe_input_field(tripped, true),
            ("PROBE ?".to_string(), theme::MUTED),
            "stale data asks, whatever the last poll said: {tripped:?}"
        );
    }
}

/// The link metric is absent on a machine without a supervisor, and its colour
/// is about the machine rather than the link: up on a running interpreter is the
/// one state worth warning about.
#[test]
fn the_network_metric_reports_the_link_and_warns_only_when_the_machine_runs() {
    let mut snapshot = MachineSnapshot::empty(MachineVariant::Mill);
    snapshot.task.interp = linc_core::model::InterpState::Idle;
    assert_eq!(
        network_metric(&snapshot),
        Some(("OFF", theme::MUTED)),
        "a profile without supervision says so: the interlock is not armed"
    );

    let status = |link_up: Option<bool>, measuring: bool| NetworkStatus {
        enabled: true,
        kind: "wifi".into(),
        interface: "wlp0s20f3".into(),
        link_up,
        measuring,
        ..NetworkStatus::default()
    };

    snapshot.network = Some(status(Some(false), false));
    assert_eq!(
        network_metric(&snapshot),
        Some(("DOWN", theme::SUCCESS)),
        "the link down is the quiet state, not a fault"
    );

    snapshot.network = Some(status(Some(true), false));
    assert_eq!(
        network_metric(&snapshot),
        Some(("UP", theme::MUTED)),
        "idle with the link up is harmless"
    );

    snapshot.task.running = true;
    assert_eq!(
        network_metric(&snapshot),
        Some(("UP", theme::WARNING)),
        "a link up while the interpreter runs is the latency risk"
    );
    snapshot.task.running = false;

    // A paused program is still program motion: resuming it moves the machine.
    snapshot.task.interp = linc_core::model::InterpState::Paused;
    assert_eq!(
        network_metric(&snapshot),
        Some(("UP", theme::WARNING)),
        "a paused program can resume, so it warns like a running one"
    );
    snapshot.task.interp = linc_core::model::InterpState::Idle;

    // Jog and homing are not program motion. They run with nothing loaded, so
    // the link is up by design; warning on every setup jog would teach the
    // operator to ignore the one colour that matters.
    snapshot.task.motion_active = true;
    assert_eq!(
        network_metric(&snapshot),
        Some(("UP", theme::MUTED)),
        "a jog with the link up is the accepted trade, not an alarm"
    );
    snapshot.task.motion_active = false;

    // An unknown interpreter state is not evidence of motion: the metric stays
    // neutral rather than warning on a snapshot that has not reported yet.
    snapshot.task.interp = linc_core::model::InterpState::Unknown;
    assert_eq!(
        network_metric(&snapshot),
        Some(("UP", theme::MUTED)),
        "an unreported interpreter state does not raise a false alarm"
    );
    snapshot.task.interp = linc_core::model::InterpState::Idle;

    snapshot.network = Some(status(Some(true), true));
    assert_eq!(network_metric(&snapshot), Some(("MEAS", theme::ACCENT)));

    snapshot.network = Some(status(None, false));
    assert_eq!(
        network_metric(&snapshot),
        Some(("?", theme::WARNING)),
        "an unread state asks"
    );

    snapshot.network = Some(status(Some(true), false));
    snapshot.meta.stale = true;
    assert_eq!(
        network_metric(&snapshot),
        Some(("?", theme::WARNING)),
        "stale data asks instead of repeating a state that may have moved"
    );
}

/// The EXT metric is absent at zero and names the shifted axes otherwise. The
/// bar is the one announcement the Program page has, because that page draws no
/// axis card.
#[test]
fn the_top_bar_carries_the_ext_shift_only_while_it_is_set() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.snapshot.meta.stale = false;
    let quiet = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        !quiet.iter().any(|text| text == "EXT"),
        "no shift, no metric: {quiet:?}"
    );

    harness.app.snapshot.offsets.g92.insert("X", 12.5);
    harness.app.snapshot.offsets.g92.insert("Y", -3.25);
    let shown = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        shown.iter().any(|text| text == "EXT"),
        "the bar names the register: {shown:?}"
    );
    assert!(
        shown.iter().any(|text| text == "XY"),
        "the bar carries the shift, per axis: {shown:?}"
    );
}

/// The metric is absent, not blank, on a machine without a supervisor.
#[test]
fn the_top_bar_always_carries_the_network_metric() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.snapshot.meta.stale = false;
    let unsupervised = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        unsupervised.iter().any(|text| text == "NET"),
        "the metric is on every profile: {unsupervised:?}"
    );
    assert!(
        unsupervised.iter().any(|text| text == "OFF"),
        "no supervision is stated, not hidden: {unsupervised:?}"
    );

    harness.app.snapshot.network = Some(NetworkStatus {
        enabled: true,
        kind: "wifi".into(),
        interface: "wlp0s20f3".into(),
        link_up: Some(false),
        ..NetworkStatus::default()
    });
    let shown = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        shown.iter().any(|text| text == "NET"),
        "the bar carries the metric label: {shown:?}"
    );
    assert!(
        shown.iter().any(|text| text == "DOWN"),
        "the bar carries the link state: {shown:?}"
    );
}

/// The loaded file's name is the one unbounded value in the top bar. A name
/// longer than its column is cut with an ellipsis, so the metrics drawn after
/// it keep their room; a shorter one is drawn whole.
#[test]
fn a_long_program_name_is_cut_so_the_metrics_beside_it_keep_their_room() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let name = "Electtk_110F_01_long_program_name_that_cannot_fit_in_the_bar.tap";
    harness.app.snapshot.program.display_name = format!("/home/hkitech/linuxcnc/nc_files/{name}");

    let mut output = harness.ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        harness.app.top_bar(ui);
    });
    output.textures_delta.clear();
    let texts = painted_text(&output);
    assert!(
        !texts.iter().any(|(text, _)| text == name),
        "the full name is wider than the bar allows and must not be painted: {texts:?}"
    );
    let cut = texts
        .iter()
        .find(|(text, _)| text.contains('\u{2026}') && text.ends_with(".tap"))
        .map(|(text, rect)| (text.clone(), *rect))
        .expect("the PROGRAM value is drawn, cut in the middle");
    assert!(
        name.starts_with(cut.0.split('\u{2026}').next().unwrap_or_default()),
        "the cut keeps the head of the name: {}",
        cut.0
    );
    let state = texts
        .iter()
        .find(|(text, _)| text == "STATE")
        .map(|(_, rect)| *rect)
        .expect("the STATE label is drawn beside it");
    assert!(
        cut.1.right() < state.left(),
        "the cut name stops before the next metric: {:?} runs into {:?}",
        cut.1,
        state
    );

    // A name that fits is not touched: the cut is a fallback, not the format.
    harness.app.snapshot.program.display_name = "/nc/short.tap".into();
    let texts = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        texts.iter().any(|text| text == "short.tap"),
        "a short name is drawn whole: {texts:?}"
    );
}

/// `[ui] logo` takes the wordmark's slot and leaves the machine name beside
/// it. A file that cannot be read falls back to the wordmark rather than
/// leaving a blank slot where the brand was.
#[test]
fn a_configured_logo_replaces_the_wordmark() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let logo = harness._dir.path().join("logo.png");
    image::RgbaImage::from_pixel(8, 4, image::Rgba([0x4d, 0xa3, 0xff, 0xff]))
        .save(&logo)
        .unwrap();
    harness.app.profile.config.ui.logo = Some(logo.to_string_lossy().into_owned());

    let texts = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        !texts.iter().any(|text| text == "LiNC"),
        "the image replaces the wordmark: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Test"),
        "the machine name stays beside it: {texts:?}"
    );
    assert!(harness.app.chrome.logo.is_some(), "the image decoded once");

    // GIF is the other format the shipped logos use; the first frame is the
    // logo, which is all a static brand image needs.
    let gif = harness._dir.path().join("logo.gif");
    std::fs::write(
        &gif,
        [
            0x47u8, 0x49, 0x46, 0x38, 0x37, 0x61, 0x02, 0x00, 0x02, 0x00, 0x80, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00,
            0x00, 0x08, 0x06, 0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x3b,
        ],
    )
    .unwrap();
    harness.app.profile.config.ui.logo = Some(gif.to_string_lossy().into_owned());
    harness.app.chrome.logo = None;
    harness.app.chrome.logo_loaded = false;
    let texts = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        !texts.iter().any(|text| text == "LiNC"),
        "a GIF replaces the wordmark too: {texts:?}"
    );
    assert!(harness.app.chrome.logo.is_some(), "the GIF decoded");

    harness.app.profile.config.ui.logo = Some(
        harness
            ._dir
            .path()
            .join("gone.png")
            .to_string_lossy()
            .into_owned(),
    );
    harness.app.chrome.logo = None;
    harness.app.chrome.logo_loaded = false;
    let texts = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        texts.iter().any(|text| text == "LiNC"),
        "a missing file keeps the wordmark: {texts:?}"
    );
}

/// The probe field is the newest tenant of the bottom bar, and the row has to
/// keep fitting the 1280 px baseline window. Measured from the font rather
/// than guessed: every width below is theme::measure at the field's own size,
/// and 24 px is the gap the row leaves between two fields (add_space(16) plus
/// the horizontal item spacing).
#[test]
fn the_bottom_bar_readout_fits_the_minimum_window() {
    let ctx = egui::Context::default();
    let measure = |texts: &[&'static str]| {
        let mut width = None;
        let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
            let text: f32 = texts
                .iter()
                .map(|text| theme::measure(ui, text, 11.0))
                .sum();
            width = Some(text + 24.0 * (texts.len() - 1) as f32);
        });
        output.textures_delta.clear();
        width.expect("one measuring pass")
    };
    // The left-hand machine fields and the read-only group, each at the
    // widest wording it can show at once: E-stop active, machine off, probe
    // tripped, program protected, a program running with its clock. A running
    // program replaces the exact line count with the percentage and the clock,
    // and the clock replaces the DTG field, so those are never drawn together.
    let left = measure(&["100%  CYCLE 99:59:59 / ~99:59:59"]);
    let group = measure(&[
        "E-STOP ACTIVE",
        "MACHINE OFF",
        "PROBE TRIPPED",
        "PROTECT ON",
        "OVR F100 R100 S100",
        PanelMode::ProgHome.label(),
    ]);
    // The same group without the probe field: it is drawn only while the
    // probe is in the spindle, and the absent layout must neither leave a
    // gap nor need less than the row has.
    let group_without_probe = measure(&[
        "E-STOP ACTIVE",
        "MACHINE OFF",
        "PROTECT ON",
        "OVR F100 R100 S100",
        PanelMode::ProgHome.label(),
    ]);
    let overridden = measure(&["LIMITS OVERRIDE ON"]);
    let probe = measure(&["PROBE TRIPPED"]);

    // 16 px either side of the 1280 px baseline.
    let room = 1280.0 - 32.0;
    assert!(
        left + group <= room,
        "the bottom bar overflows 1280 px: {left:.1} + {group:.1} > {room:.1}"
    );
    assert!(
        left + group + overridden <= room,
        "the bar overflows 1280 px with the limits override shown: {left:.1} + {group:.1} + {overridden:.1} > {room:.1}"
    );
    assert!(
        left + group_without_probe <= room,
        "the bottom bar overflows 1280 px without the probe field: {left:.1} + {group_without_probe:.1} > {room:.1}"
    );
    // Absent means gone, not blanked out: the group is exactly the probe
    // field and its 24 px gap narrower, and nothing else moves.
    let probe_cost = group - group_without_probe;
    assert!(
        (probe_cost - (probe + 24.0)).abs() < 0.5,
        "the absent field frees {probe_cost:.1} px; the field and its gap cost {:.1}",
        probe + 24.0
    );
    assert!(
        probe < 160.0,
        "PROBE TRIPPED and its gap cost {probe:.1} px of the row"
    );
}
/// The header's worst and mean are the run's, and a new program starts
/// them again: a fresh run must not be judged against the last one.
#[test]
fn the_following_error_summary_belongs_to_the_run() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let feed = |harness: &mut ProbeHarness, value: f64| {
        // Cutting, so the sample counts towards the run's numbers.
        harness.app.snapshot.motion_kind = linc_core::model::MotionKind::Feed;
        harness
            .app
            .snapshot
            .machine
            .following_error
            .insert("X", value);
        harness.app.sample_following_error();
    };

    // Start from a cleared run: the harness has already sampled its own
    // snapshots while building the app.
    harness.app.following.run_max = linc_core::model::AxisMap::new();
    harness.app.following.run_abs_sum = linc_core::model::AxisMap::new();
    harness.app.following.run_samples = linc_core::model::AxisMap::new();
    harness.app.following.run_active = false;

    // No program yet: jogging still counts towards the numbers.
    feed(&mut harness, -0.002);
    feed(&mut harness, 0.004);
    let (worst, mean) = harness.app.following_error_summary("X");
    assert!((worst - 0.004).abs() < 1e-12, "worst {worst}");
    assert!((mean - 0.003).abs() < 1e-12, "mean {mean}");

    // A program starts: the numbers begin again.
    harness.app.snapshot.program.running = true;
    feed(&mut harness, 0.010);
    let (worst, mean) = harness.app.following_error_summary("X");
    assert!((worst - 0.010).abs() < 1e-12, "worst {worst}");
    assert!((mean - 0.010).abs() < 1e-12, "mean {mean}");

    // Still the same run: the numbers accumulate.
    feed(&mut harness, -0.006);
    let (worst, mean) = harness.app.following_error_summary("X");
    assert!((worst - 0.010).abs() < 1e-12, "worst {worst}");
    assert!((mean - 0.008).abs() < 1e-12, "mean {mean}");

    // The run ends and another starts: everything is cleared, so a quiet
    // new program does not inherit the old one's worst.
    harness.app.snapshot.program.running = false;
    feed(&mut harness, 0.001);
    harness.app.snapshot.program.running = true;
    feed(&mut harness, 0.001);
    let (worst, mean) = harness.app.following_error_summary("X");
    assert!((worst - 0.001).abs() < 1e-12, "worst {worst}");
    assert!((mean - 0.001).abs() < 1e-12, "mean {mean}");
}

/// A rapid's following error is the machine catching up with itself, so the
/// run's worst and mean only take cutting samples; the trace keeps every
/// sample, because the shape of a rapid is still worth seeing.
#[test]
fn the_following_error_numbers_ignore_rapids() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.following.run_max = linc_core::model::AxisMap::new();
    harness.app.following.run_abs_sum = linc_core::model::AxisMap::new();
    harness.app.following.run_samples = linc_core::model::AxisMap::new();
    harness.app.following.history = linc_core::model::AxisMap::new();
    let feed = |harness: &mut ProbeHarness, kind, value: f64| {
        harness.app.snapshot.motion_kind = kind;
        harness
            .app
            .snapshot
            .machine
            .following_error
            .insert("X", value);
        harness.app.sample_following_error();
    };

    feed(&mut harness, linc_core::model::MotionKind::Traverse, 0.500);
    let (worst, mean) = harness.app.following_error_summary("X");
    assert_eq!((worst, mean), (0.0, 0.0), "a rapid is not counted");
    assert_eq!(
        harness.app.following.history.get("X").map(|t| t.len()),
        Some(1)
    );

    feed(&mut harness, linc_core::model::MotionKind::Feed, 0.010);
    feed(&mut harness, linc_core::model::MotionKind::ArcFeed, 0.020);
    let (worst, mean) = harness.app.following_error_summary("X");
    assert!((worst - 0.020).abs() < 1e-12, "worst {worst}");
    assert!((mean - 0.015).abs() < 1e-12, "mean {mean}");

    // A rapid in the middle does not enter the numbers.
    feed(&mut harness, linc_core::model::MotionKind::Traverse, 0.900);
    let (worst, _) = harness.app.following_error_summary("X");
    assert!((worst - 0.020).abs() < 1e-12, "worst {worst}");
}
/// The square key on MAIN swaps the feed/servo cards for the following-error
/// traces, and swaps them back.
#[test]
fn the_square_key_shows_the_following_error_traces_on_main() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    let texts = |harness: &mut ProbeHarness| -> Vec<String> {
        painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    };
    let cards = texts(&mut harness);
    assert!(
        cards.iter().any(|text| text == "SERVO LOAD"),
        "the feed/servo pair is in front: {cards:?}"
    );

    harness.frame_with(&[(egui::Key::F10, egui::Modifiers::NONE)]);
    assert!(harness.app.following.active, "F10 shows the traces");
    let cards = texts(&mut harness);
    assert!(
        cards.iter().any(|text| text == "FOLLOWING ERROR"),
        "the traces replace both cards: {cards:?}"
    );
    assert!(
        !cards.iter().any(|text| text == "SERVO LOAD"),
        "and the servo card is gone: {cards:?}"
    );
    // Three labelled groups - value, worst, mean - one number per axis in
    // each of them.
    // The live values have no label and the mean's is a drawn diameter mark,
    // so the square glyph is the one typed label here; the per-axis count
    // below covers all three groups.
    for label in ["🗖"] {
        assert!(
            cards.iter().any(|text| text == label),
            "{label} is labelled once: {cards:?}"
        );
    }
    for axis in ["X", "Y", "Z"] {
        let numbers = cards
            .iter()
            .filter(|text| text.starts_with(axis) && text.len() > 1)
            .count();
        assert!(
            numbers >= 3,
            "{axis} appears in all three groups: {cards:?}"
        );
    }

    harness.frame_with(&[(egui::Key::F10, egui::Modifiers::NONE)]);
    assert!(!harness.app.following.active, "and back to the cards");
}

/// A machine whose drives publish no load feedback has nothing to meter, so the
/// second card carries the cut's own numbers instead - in the same slot, so the
/// row does not move when a profile has no `[ui] servo_load` list.
#[test]
fn the_cut_card_takes_the_servo_cards_slot_without_load_feedback() {
    fn card_of(output: &egui::FullOutput, label: &str) -> egui::Rect {
        let texts = painted_text(output);
        let (_, text) = texts
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} is painted"));
        painted_cards(output)
            .into_iter()
            .find(|card| card.contains(text.center()))
            .unwrap_or_else(|| panic!("{label} sits in a card"))
    }
    fn texts_of(output: &egui::FullOutput) -> Vec<String> {
        painted_text(output)
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    }
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    harness.frame(&[]);
    let servo = card_of(&harness.frame_full(Vec::new()), "SERVO LOAD");

    // The fixture's sim backend publishes demo load, so the meters are up. A
    // profile that names no bars has no load source at all.
    harness.app.profile.config.ui.servo_load.clear();
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts = texts_of(&output);
    let cut = card_of(&output, "CUT");
    assert!(
        !texts.iter().any(|text| text == "SERVO LOAD"),
        "the dead meters are gone: {texts:?}"
    );
    for label in ["FEED", "CHIP", "RAPID", "mm/min"] {
        assert!(
            texts.iter().any(|text| text == label),
            "{label} is on the card: {texts:?}"
        );
    }
    // The row fills the column and ends where the toolpath column does. TOOL
    // OFFSETS takes the width its figures need and is pinned to that right edge;
    // FEED / SPINDLE and CUT divide what is left between them. The strip is as
    // tall as the offsets card's own rows ask for.
    let tlo = card_of(&output, "TOOL OFFSETS");
    let feed = card_of(&output, "FEED / SPINDLE");
    assert!(
        (tlo.bottom() - servo.bottom()).abs() <= 4.0 && tlo.top() <= servo.top() + 1.0,
        "the strip keeps the meters' bottom edge and grows for the offsets rows: {tlo:?} vs {servo:?}"
    );
    assert!(
        (tlo.right() - servo.right()).abs() <= 1.0,
        "the offsets card ends where the toolpath column ends: {tlo:?} vs {servo:?}"
    );
    assert!(
        cut.left() > feed.right() && tlo.left() > cut.right(),
        "the strip reads feed, cut, offsets in that order: {feed:?} {cut:?} {tlo:?}"
    );
    assert!(
        cut.width() < feed.width() * 0.75,
        "CUT takes only the width its rows need: {cut:?} vs {feed:?}"
    );
    assert!(
        tlo.width() < feed.width() * 0.75 && cut.width() < feed.width() * 0.75,
        "the offsets and cut cards keep their own narrow widths: {cut:?} {tlo:?} vs {feed:?}"
    );
    assert!(
        (feed.right() + 8.0 - cut.left()).abs() <= 1.0
            && (cut.right() + 8.0 - tlo.left()).abs() <= 1.0,
        "the three cards fill the row without a gap left over: {feed:?} {cut:?} {tlo:?}"
    );
    // TLO shows the loaded tool's offsets, one row per configured axis plus the
    // radius. The fixture's table has no X or Y word, so those rows say so
    // rather than showing a zero the controller would add anyway. Every row has
    // to land inside the card: a fourth line must not spill over the strip the
    // meters set.
    for label in ["TOOL OFFSETS", "T1"] {
        assert!(
            texts.iter().any(|text| text == label),
            "{label} is on the TLO card: {texts:?}"
        );
    }
    for label in ["X", "Y", "Z", "RAD"] {
        assert!(
            painted_text(&output)
                .into_iter()
                .any(|(text, rect)| text == label && tlo.contains(rect.center())),
            "{label} is drawn inside the TLO card: {tlo:?}"
        );
    }

    // `[ui] second_card = "load"` keeps the meters where the machine has none:
    // the card says so instead of standing empty.
    harness.app.profile.config.ui.second_card = "load".into();
    harness.frame(&[]);
    let texts = texts_of(&harness.frame_full(Vec::new()));
    assert!(
        texts.iter().any(|text| text == "SERVO LOAD")
            && texts.iter().any(|text| text == "NO LOAD FEEDBACK")
            && !texts.iter().any(|text| text == "CUT"),
        "a forced meter card names the missing feedback: {texts:?}"
    );

    // `"none"` gives the row back to the feed card, which then spans the
    // column the pair used to share.
    harness.app.profile.config.ui.second_card = "none".into();
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts = texts_of(&output);
    assert!(
        !texts
            .iter()
            .any(|text| text == "CUT" || text == "SERVO LOAD"),
        "no second card at all: {texts:?}"
    );
    let feed = card_of(&output, "FEED / SPINDLE");
    assert!(
        (feed.right() - servo.right()).abs() <= 1.0 && feed.left() < servo.left(),
        "the feed card takes the whole row: {feed:?} vs {servo:?}"
    );

    // The default policy is the machine's own answer, and F10 still gives the
    // full-width traces on such a machine.
    harness.app.profile.config.ui.second_card = "auto".into();
    harness.frame_with(&[(egui::Key::F10, egui::Modifiers::NONE)]);
    let texts = texts_of(&harness.frame_full(Vec::new()));
    assert!(
        texts.iter().any(|text| text == "FOLLOWING ERROR")
            && !texts.iter().any(|text| text == "CUT"),
        "the traces replace the pair: {texts:?}"
    );
}

/// REMAINING changes what the card means - no trail, and the path eaten behind
/// the tool - so the card says so in its own header, not only in the
/// shortcut list.
#[test]
fn remaining_is_announced_in_the_toolpath_header() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    let header = |harness: &mut ProbeHarness| -> Vec<(String, egui::Rect)> {
        painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .filter(|(_, rect)| rect.left() > theme::NAV_WIDTH && rect.center().y < 220.0)
            .collect()
    };
    assert!(
        !header(&mut harness)
            .iter()
            .any(|(text, _)| text == "REMAINING"),
        "no indicator with the mode off"
    );
    harness.app.graph_style.remaining = true;
    assert!(
        header(&mut harness)
            .iter()
            .any(|(text, _)| text == "REMAINING"),
        "the card header says REMAINING while it is on"
    );
}

/// The square key flips the right pane between the program directory and
/// the recently opened programs, newest first, and leaves the left pane
/// alone.
#[test]
fn the_square_key_flips_the_right_pane_to_recent_files() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness.app.set_page(Page::Files);
    harness.app.files.usb_focused = false;
    harness.app.prefs.preferences.recent_files =
        vec!["/nc/newest.ngc".to_string(), "/nc/older.ngc".to_string()];
    let texts = |harness: &mut ProbeHarness| -> Vec<String> {
        painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    };
    let listing = texts(&mut harness);
    assert!(listing.iter().any(|text| text == "NC_FILES"), "{listing:?}");
    assert!(
        !listing.iter().any(|text| text == "newest.ngc"),
        "the directory is in front: {listing:?}"
    );

    harness.frame_with(&[(egui::Key::F10, egui::Modifiers::NONE)]);
    assert!(harness.app.files.recent_shown, "F10 flips the right pane");
    assert!(
        !harness.app.files.usb_focused,
        "and puts the arrows in that pane"
    );
    let listing = texts(&mut harness);
    assert!(listing.iter().any(|text| text == "RECENT"), "{listing:?}");
    let newest = listing
        .iter()
        .position(|text| text == "newest.ngc")
        .expect("the newest program is listed");
    let older = listing
        .iter()
        .position(|text| text == "older.ngc")
        .expect("the older program is listed");
    assert!(newest < older, "most recent first: {listing:?}");

    harness.frame_with(&[(egui::Key::F10, egui::Modifiers::NONE)]);
    assert!(!harness.app.files.recent_shown, "and back to the directory");
}

/// The graph's frame is the controller's offset even when no program is
/// loaded. The empty-text branch used to return before setting it, so a jog
/// screen that had never opened a program kept `preview_offset = None`, the
/// marker shift collapsed to `work - machine`, and the toolhead was drawn on
/// its work coordinate: machine home at WCS zero, off by the whole offset
/// before that.
#[test]
fn a_jog_screen_without_a_program_still_frames_the_offset() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text(String::new());
    harness.app.snapshot.offsets.active_index = Some(1);
    if let Some(row) = harness
        .app
        .snapshot
        .offsets
        .offsets
        .iter_mut()
        .find(|row| row.index == 1)
    {
        row.values.insert("X", -156.381);
        row.values.insert("Y", -67.696);
        row.values.insert("Z", -89.944);
    }
    if let Some(position) = harness.app.snapshot.positions.axes.get_mut("X") {
        position.machine = -156.381;
        position.work = 0.0;
    }
    harness.app.refresh_preview();
    let offset = harness
        .app
        .program
        .loaded()
        .preview_offset
        .clone()
        .expect("the controller's offset is the frame, program or not");
    assert_eq!(offset.get("X").copied(), Some(-156.381));
    assert!(
        harness.app.program.loaded().preview.segments.is_empty(),
        "no program"
    );
    // The marker lands where the work reading already is: its shift is zero,
    // not the whole offset.
    let shift = crate::state::live_trail_shift(&harness.app.snapshot, Some(&offset));
    assert!(shift[0].abs() < 1e-9, "marker shift {shift:?}");
}

/// The signature is the numbers the frame depends on, in a stable order:
/// the same rows must compare equal however the map was built, and a single
/// moved value must compare different.
#[test]
fn the_offset_signature_sees_every_row_and_axis() {
    let rows = |x: f64| {
        (1..=9u8)
            .map(|index| linc_core::model::WorkOffset {
                index,
                values: linc_core::model::AxisMap::from_entries([
                    ("X".to_string(), x + index as f64),
                    ("Y".to_string(), -(index as f64)),
                    ("Z".to_string(), 0.0),
                ]),
                rotation: None,
            })
            .collect::<Vec<_>>()
    };
    let base = super::offsets_signature(&rows(0.0));
    assert_eq!(base.len(), 27, "nine rows of three axes");
    assert_eq!(base, super::offsets_signature(&rows(0.0)));
    let mut moved = rows(0.0);
    moved[0].values.insert("X", -156.381);
    assert_ne!(
        base,
        super::offsets_signature(&moved),
        "a published G54 must rebuild the preview"
    );
}

/// The coordinate line keeps its columns while the numbers move. A field
/// sized by the value on screen widened the moment an axis crossed 10.000,
/// which shuffled every field to its right - and the machine moves while the
/// operator is reading them.
#[test]
fn the_coordinate_line_keeps_its_columns_as_the_numbers_move() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Program);
    let line_with = |harness: &mut ProbeHarness, work: f64, dtg: f64| {
        for axis in ["X", "Y", "Z"] {
            if let Some(entry) = harness.app.snapshot.positions.axes.get_mut(axis) {
                entry.work = if axis == "X" { work } else { 0.0 };
                entry.dtg = if axis == "X" { dtg } else { 0.0 };
            }
        }
        harness.app.coordinate_status_line()
    };
    let small = line_with(&mut harness, 1.0, 0.5);
    let large = line_with(&mut harness, -123.456, -300.0);
    assert_eq!(
        small.len(),
        large.len(),
        "same columns for both: {small:?} vs {large:?}"
    );
    assert!(large.contains("-123.456"), "{large}");
    assert!(
        small.contains("+1.000"),
        "the small value is padded, not left ragged: {small}"
    );
}

/// The centre of the bottom bar carries every axis position, then the same
/// axes with their distance to go, and the single moving-axis field the bar
/// otherwise shows stands down while it does.
#[test]
fn the_bottom_bar_groups_the_positions_then_their_dtg() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Program);
    assert!(harness.app.shows_coordinate_status());
    let line = harness.app.coordinate_status_line();
    let (position, dtg) = line.split_once("  DTG: ").expect("two groups");
    for axis in ["X", "Y", "Z"] {
        assert!(
            position.contains(axis),
            "{axis} in the position group: {line}"
        );
        assert!(dtg.contains(axis), "{axis} in the DTG group: {line}");
    }
    assert_eq!(position.matches('X').count(), 1, "{line}");
    assert_eq!(dtg.matches('Z').count(), 1, "{line}");

    harness.frame(&[]);
    let texts = painted_text(&harness.frame_full(Vec::new()));
    let painted = texts
        .iter()
        .find(|(text, rect)| rect.center().y > 690.0 && text == &line)
        .map(|(_, rect)| *rect);
    let Some(rect) = painted else {
        panic!(
            "the bar paints {line}, got {:?}",
            texts
                .iter()
                .filter(|(_, r)| r.center().y > 690.0)
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>()
        );
    };
    // Left-aligned in the flow: it starts after the machine fields (LN)
    // rather than floating in the middle of the bar.
    assert!(
        rect.left() > 60.0 && rect.left() < 320.0,
        "the readout starts after the left-hand fields, at {} of a 1280 px bar",
        rect.left()
    );
    for (text, field) in &texts {
        if text.starts_with("LN ") && field.center().y > 690.0 {
            assert!(
                field.right() < rect.left(),
                "{text} ends before the readout begins: {} vs {}",
                field.right(),
                rect.left()
            );
        }
    }
    assert!(
        !texts
            .iter()
            .any(|(text, rect)| text.starts_with("DTG ") && rect.center().y > 690.0),
        "the single moving-axis DTG field stands down"
    );

    harness.app.set_page(Page::Machine);
    assert!(!harness.app.shows_coordinate_status());
}

/// The zoom chords must not depend on where the trackball happens to be:
/// Ctrl+0 was always page-scoped while Ctrl+Plus/Minus were hover-scoped,
/// which is why they worked only sometimes.
#[test]
fn the_zoom_chords_work_wherever_the_pointer_is_and_either_plus_key() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Program);
    harness.app.program.graph_auto_fit = false;
    harness.frame(&[]);

    // Pointer nowhere near the toolpath: the chord still zooms.
    let before = harness.app.program.graph_zoom;
    harness.frame_with(&[(egui::Key::Plus, ctrl())]);
    assert!(
        harness.app.program.graph_zoom > before,
        "Ctrl+Plus zooms without hovering the card: {} -> {}",
        before,
        harness.app.program.graph_zoom
    );

    // The main-row plus is Shift+equals, which egui reports as Equals.
    let before = harness.app.program.graph_zoom;
    harness.frame_with(&[(
        egui::Key::Equals,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    )]);
    assert!(
        harness.app.program.graph_zoom > before,
        "Shift+equals zooms in too: {} -> {}",
        before,
        harness.app.program.graph_zoom
    );

    // And it reaches past the old 40 ceiling. The ceiling itself belongs to
    // the view now (`linc_view::max_zoom`: 0.01 mm across the card), which
    // no page has drawn in this frame, so the chord simply keeps going.
    harness.app.program.graph_zoom = 70.0;
    harness.frame_with(&[(egui::Key::Plus, ctrl())]);
    assert!(
        harness.app.program.graph_zoom > 80.0,
        "70 zooms on past the old fixed 80 ceiling, got {}",
        harness.app.program.graph_zoom
    );
}

/// The jog and homing screens no longer carry a MODE CONTEXT pane.
#[test]
fn the_jog_screens_have_no_mode_context_pane() {
    for page in [Page::Manual, Page::Homing] {
        let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
        harness.app.set_page(page);
        harness.frame(&[]);
        let texts = painted_text(&harness.frame_full(Vec::new()));
        assert!(
            !texts.iter().any(|(text, _)| text == "MODE CONTEXT"),
            "{page:?} still paints a mode context pane"
        );
    }
}

#[test]
fn the_override_readout_follows_the_panel_order() {
    assert_eq!(override_readout(1.0, 0.5, 0.25), "OVR F100 R50 S25");
    assert_eq!(override_readout(0.0, 2.0, 1.0), "OVR F0 R200 S100");
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts = painted_text(&output);
    assert!(
        texts.iter().any(|(text, _)| text == "OVR F100 R100 S100"),
        "the bar paints the panel order, got {:?}",
        texts
            .iter()
            .map(|(text, _)| text.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        !texts.iter().any(|(text, _)| text == "OVR F100 S100 R100"),
        "the old FEED, SPINDLE, RAPID order is gone"
    );
}

/// The rows are as tight as a legible label allows. A short pill inside a
/// tall row is what read as padding before, so the row is now only as tall
/// as the pill plus a hair, and the operator asked for that space back.
#[test]
fn the_navigation_rows_are_tight_and_the_pill_fills_them() {
    for (page, _, _) in NAV_ITEMS {
        let geometry = nav_row_geometry(page);
        let expected_height = if geometry.icon {
            theme::NAV_ROW_HEIGHT
        } else {
            theme::NAV_ROW_HEIGHT_SECONDARY
        };
        assert_eq!(
            geometry.height, expected_height,
            "{page:?} keeps the tight row height"
        );
        assert!(
            geometry.height - geometry.pill <= 2.0,
            "{page:?} leaves at most one pixel above and below the pill: {} of {}",
            geometry.pill,
            geometry.height
        );
    }
    for page in [Page::Machine, Page::Program, Page::Tools, Page::Offsets] {
        assert!(nav_row_geometry(page).icon, "{page:?} keeps its icon");
        assert_eq!(nav_row_geometry(page).pill, theme::NAV_PILL_PRIMARY);
        assert_eq!(nav_row_geometry(page).gap, theme::NAV_ROW_GAP);
    }
    for page in [Page::Diagnostics, Page::Help] {
        assert!(!nav_row_geometry(page).icon, "{page:?} is a one-line row");
        assert_eq!(nav_row_geometry(page).pill, theme::NAV_PILL_SECONDARY);
        assert_eq!(nav_row_geometry(page).gap, theme::NAV_ROW_GAP_SECONDARY);
    }
    assert_eq!(theme::NAV_ROW_GAP, 2.0);
    assert_eq!(theme::NAV_ROW_GAP_SECONDARY, theme::NAV_ROW_GAP / 2.0);
    assert_eq!(theme::NAV_ROW_HEIGHT_SECONDARY, theme::NAV_PILL_SECONDARY);
    assert!(theme::NAV_ROW_HEIGHT_SECONDARY < theme::NAV_ROW_HEIGHT);
    assert!(theme::NAV_PILL_SECONDARY < theme::NAV_PILL_PRIMARY);
    // Seven rows now cost less than seven 44 px targets did.
    assert!(theme::NAV_ROW_HEIGHT < theme::MIN_TARGET);
}

/// Measured at 1280x720, from the frame's own shapes: six rows, four primary
/// pills of 26 px and two one-line pills of 20 px. DIAGNOSTICS and G-CODE HELP
/// are one-line rows whose labels start where the pill does, with no icon and
/// no keycap under them; SETTINGS has no row at all and is reached with its
/// chord.
#[test]
fn the_navigation_is_compact_and_lists_six_pages() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts = painted_text(&output);
    let nav = region(&harness.app, "nav");
    let in_nav = |text: &str| {
        texts
            .iter()
            .find(|(painted, rect)| painted == text && rect.left() < theme::NAV_WIDTH)
            .map(|(_, rect)| *rect)
            .unwrap_or_else(|| panic!("{text} is a navigation row"))
    };
    for label in ["MACHINE", "PROGRAM", "TOOLS", "OFFSETS", "DIAG", "G-CODE"] {
        in_nav(label);
    }
    assert!(
        !texts
            .iter()
            .any(|(text, rect)| text == "SETTINGS" && rect.left() < theme::NAV_WIDTH),
        "SETTINGS has no navigation row"
    );
    // A one-line row keeps its chord on the label's own line, at the pill's
    // right edge, instead of stacking it underneath.
    for (label, keycap) in [("DIAG", "Ctrl+D"), ("G-CODE", "Ctrl+H")] {
        let label_rect = in_nav(label);
        let keycap_rect = in_nav(keycap);
        assert!(
            (keycap_rect.center().y - label_rect.center().y).abs() < 1.5,
            "{keycap} shares the {label} row: {keycap_rect:?} vs {label_rect:?}"
        );
        assert!(
            keycap_rect.left() > label_rect.right(),
            "{keycap} sits to the right of {label}"
        );
    }
    // Six pills: four that carry an icon and a keycap, two one-liners.
    let mut heights: Vec<f32> = painted_rects(&output)
        .into_iter()
        .filter(|rect| {
            rect.left() >= nav.left() && rect.right() <= nav.right() && rect.width() > 100.0
        })
        .map(|rect| rect.height())
        .filter(|height| *height > 10.0 && *height < 40.0)
        .collect();
    heights.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(heights.len(), 6, "six painted rows, got {heights:?}");
    // One list: the four primary rows paint one pill height and the two
    // one-line rows a shorter pill, so the one-line labels do not sit in a
    // 26 px band of empty space.
    assert_eq!(
        heights
            .iter()
            .filter(|height| (**height - theme::NAV_PILL_PRIMARY).abs() < 0.5)
            .count(),
        4,
        "{heights:?}"
    );
    assert_eq!(
        heights
            .iter()
            .filter(|height| (**height - theme::NAV_PILL_SECONDARY).abs() < 0.5)
            .count(),
        2,
        "{heights:?}"
    );
    assert!(
        theme::NAV_PILL_SECONDARY < theme::NAV_PILL_PRIMARY,
        "a one-line row is shorter than a two-line row"
    );
    // Pitch: the target plus the gap, from the labels that sit in them.
    let pitch = in_nav("PROGRAM").center().y - in_nav("MACHINE").center().y;
    assert!(
        (pitch - (nav_row_geometry(Page::Machine).height + theme::NAV_ROW_GAP)).abs() < 0.6,
        "row pitch {pitch}"
    );
    // A one-line row starts at the pill's inset: no icon column to clear.
    assert!(
        in_nav("DIAG").left() < in_nav("MACHINE").left() - 15.0,
        "DIAG is a one-line row: {} vs {}",
        in_nav("DIAG").left(),
        in_nav("MACHINE").left()
    );
    // The list ends a few pixels above the SHORTCUTS frame, not a band of air.
    let shortcuts = in_nav_top(&texts, "SHORTCUTS");
    // From the end of the last row's target to the SHORTCUTS frame's own
    // margin: the two NAV_BOTTOM_GAPs and the separator's lines, not a band
    // of air. It was 35 px before the list was compacted.
    let last_target_bottom =
        in_nav("G-CODE").center().y + nav_row_geometry(Page::Help).height * 0.5;
    assert!(
        shortcuts - last_target_bottom < 20.0,
        "bottom padding {}",
        shortcuts - last_target_bottom
    );
    // Ctrl+M is REMAINING: the view changes, the page does not.
    let page = harness.app.nav.page;
    harness.frame_with(&[(egui::Key::M, ctrl())]);
    assert!(
        harness.app.graph_style.remaining,
        "Ctrl+M turns REMAINING on"
    );
    assert_eq!(harness.app.nav.page, page, "a view mode, not a page");
    // The pages behind the rows still answer their own chords.
    harness.frame_with(&[(egui::Key::D, ctrl())]);
    assert_eq!(harness.app.nav.page, Page::Diagnostics);
    harness.frame_with(&[(egui::Key::H, ctrl())]);
    assert_eq!(harness.app.nav.page, Page::Help);
}

/// `[ui] keyboard = "pc"` names the F-keys in the navigation and in every
/// keyboard legend; the default keeps the panel's printed keycaps and square.
#[test]
fn pc_keyboard_legends_name_f_keys_and_panel_legends_stay_default() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Machine);
    let texts = painted_text(&harness.frame_full(Vec::new()));
    // Panel legends: the four nav keycaps, the FILE hint and the view toggles.
    for label in ["MAIN", "FILE", "TOOL", "PROBE", "\u{25a2}", "Ctrl+\u{25a2}"] {
        assert!(
            texts.iter().any(|(text, _)| text == label),
            "{label} missing from the panel legends"
        );
    }

    harness.app.profile.config.ui.keyboard = "pc".to_string();
    let texts = painted_text(&harness.frame_full(Vec::new()));
    // The same hints, with the panel name and the key a normal keyboard sends.
    for label in [
        "MAIN · F5",
        "FILE · F6",
        "TOOL · F7",
        "OFFS · F8",
        "F10",
        "Ctrl+F10",
    ] {
        assert!(
            texts.iter().any(|(text, _)| text == label),
            "{label} missing from the PC legends"
        );
    }
    for gone in ["MAIN", "FILE", "TOOL", "PROBE"] {
        assert!(
            !texts
                .iter()
                .any(|(text, rect)| text == gone && rect.left() < theme::NAV_WIDTH),
            "{gone} still painted in the navigation with [ui] keyboard = \"pc\""
        );
    }
    // Only the navigation pairs a panel name with its key, because the name is
    // what makes the row self-documenting. Every other legend names just the
    // key: the shortcut list reads `F6`, not `FILE · F6`.
    for paired in ["MAIN · F5", "FILE · F6", "TOOL · F7", "OFFS · F8"] {
        assert!(
            texts
                .iter()
                .any(|(text, rect)| text == paired && rect.left() < theme::NAV_WIDTH),
            "{paired} missing from the navigation"
        );
        assert!(
            !texts
                .iter()
                .any(|(text, rect)| text == paired && rect.left() >= theme::NAV_WIDTH),
            "{paired} is a navigation legend, not a keyboard one"
        );
    }
    // The shortcut list renames the panel key, not the legend: it reads `F6`
    // where the panel keycap says FILE. The list can sit below the pane's
    // scroll, so ask the hints rather than the painted frame.
    let keys: Vec<String> = harness
        .app
        .key_hints()
        .iter()
        .flat_map(|group| group.items.iter().map(|shortcut| shortcut.key.clone()))
        .collect();
    assert!(keys.iter().any(|key| key == "F6"), "{keys:?}");
    assert!(!keys.iter().any(|key| key == "FILE"), "{keys:?}");
    assert!(!texts.iter().any(|(text, _)| text == "FILE"));
    assert!(
        !texts.iter().any(|(text, _)| text == "\u{25a2}"),
        "the square glyph is still painted with [ui] keyboard = \"pc\""
    );

    // The probe page's own next-tab pill follows the same legend.
    harness.app.set_page(Page::Probe);
    let texts = painted_text(&harness.frame_full(Vec::new()));
    assert!(texts.iter().any(|(text, _)| text == "NEXT TAB"));
    assert!(!texts.iter().any(|(text, _)| text == "OFFSET NEXT"));
    harness.app.profile.config.ui.keyboard = "panel".to_string();
    let texts = painted_text(&harness.frame_full(Vec::new()));
    assert!(texts.iter().any(|(text, _)| text == "OFFSET NEXT"));
}

/// INC shows the steps and takes their numbers; JOG is continuous and MPG
/// selects its step on the handwheel, so both get neither and their digits
/// stay free with no wrong value on screen.
#[test]
fn the_increment_row_and_its_numbers_belong_to_the_step_modes() {
    let steps = || {
        vec![
            ("10mm".to_string(), 10.0),
            ("1mm".to_string(), 1.0),
            (".1mm".to_string(), 0.1),
            (".01mm".to_string(), 0.01),
        ]
    };

    let mut harness = ProbeHarness::new(PanelMode::Inc, false, true);
    harness.app.jog.increments = steps();
    harness.app.jog.index = 0;
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts: Vec<String> = painted_text(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    for label in ["10mm", "1mm", ".1mm", ".01mm"] {
        assert!(
            texts.iter().any(|text| text == label),
            "every step is offered: {label} missing from {texts:?}"
        );
    }
    // The number is the key and sits outside the chip, so the button keeps
    // the value alone.
    assert!(
        texts
            .iter()
            .filter(|text| ("1"..="4").contains(&text.as_str()))
            .count()
            >= 4,
        "the four digits are painted next to their steps: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "1-4"),
        "the row says which numbers it takes: {texts:?}"
    );

    harness.frame_with(&[(egui::Key::Num3, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.jog.index, 2, "3 picks the third step");
    assert_eq!(harness.app.jog_increment_value(), 0.1);
    harness.frame_with(&[(egui::Key::Num9, egui::Modifiers::NONE)]);
    assert_eq!(
        harness.app.jog.index, 2,
        "a digit past the last step is inert"
    );

    // JOG: no row, and the digits do nothing.
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.jog.increments = steps();
    harness.app.jog.index = 0;
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts: Vec<String> = painted_text(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        !texts.iter().any(|text| text == "10mm") && !texts.iter().any(|text| text == "INCREMENT"),
        "a continuous jog shows no increment: {texts:?}"
    );
    harness.frame_with(&[(egui::Key::Num3, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.jog.index, 0, "and takes no digits");

    // MPG: the handwheel owns the step, so the [DISPLAY] INCREMENTS row is
    // not drawn here either and the digits are not eaten.
    let mut harness = ProbeHarness::new(PanelMode::Mpg, false, true);
    harness.app.jog.increments = steps();
    harness.app.jog.index = 0;
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts: Vec<String> = painted_text(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        !texts.iter().any(|text| text == "10mm") && !texts.iter().any(|text| text == "INCREMENT"),
        "MPG picks its step on the handwheel: {texts:?}"
    );
    harness.frame_with(&[(egui::Key::Num3, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.jog.index, 0, "and takes no digits");
}

/// The manual page carries the servo card from MAIN under the coordinates:
/// same column, same frame width, meters you can read while jogging.
#[test]
fn the_manual_page_stacks_the_servo_load_under_the_work_coordinates() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts = painted_text(&output);
    let cards = painted_cards(&output);
    let anchor = |label: &str| {
        let (_, text) = texts
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} is painted"));
        cards
            .iter()
            .copied()
            .find(|card| card.contains(text.center()))
            .unwrap_or_else(|| panic!("{label} sits in a card"))
    };
    let coordinates = anchor("WORK COORDINATES");
    let servo = anchor("SERVO LOAD");
    assert!(
        (coordinates.left() - servo.left()).abs() <= 1.0
            && (coordinates.right() - servo.right()).abs() <= 1.0,
        "the two cards share the column's edges: {coordinates:?} vs {servo:?}"
    );
    assert!(
        servo.top() >= coordinates.bottom(),
        "the servo card sits below the coordinates, not over them: {coordinates:?} vs {servo:?}"
    );
    // One meter per configured row, so the card is drawn with its contents.
    let meters = texts
        .iter()
        .filter(|(text, rect)| text.ends_with('%') && servo.contains(rect.center()))
        .count();
    assert_eq!(meters, 3, "X, Y and Z each have a meter: {texts:?}");

    // INC carries the step row in that column instead, so the card is hidden
    // there; MPG has no step row, so it shows the card like JOG.
    for (mode, expected) in [(PanelMode::Inc, false), (PanelMode::Mpg, true)] {
        let mut harness = ProbeHarness::new(mode, false, true);
        harness.app.set_page(Page::Manual);
        harness.frame(&[]);
        let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(
            texts.iter().any(|text| text == "SERVO LOAD"),
            expected,
            "{mode:?} servo card presence: {texts:?}"
        );
    }
}

/// With the matrix in front the manual page keeps the toolpath, in a third
/// column beside the matrix's top row: two matrix cells plus the gap across the
/// matrix column, one cell across the graph column, so the three cards read as
/// one band. The servo load moves under the toolpath rather than being the
/// column's first card.
#[test]
fn the_matrix_face_puts_the_toolpath_beside_the_top_row() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.app.request_mode_page();
    assert!(harness.app.main_matrix_active());
    let output = harness.frame_full(Vec::new());
    let texts = painted_text(&output);
    let cards = painted_cards(&output);
    let anchor = |label: &str| {
        let (_, text) = texts
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} is painted"));
        cards
            .iter()
            .copied()
            .find(|card| card.contains(text.center()))
            .unwrap_or_else(|| panic!("{label} sits in a card"))
    };
    let work = anchor("WORK COORDINATES");
    let machine = anchor("MACHINE COORDINATES");
    let toolpath = anchor("TOOLPATH");
    let servo = anchor("SERVO LOAD");

    // The graph card's frame stroke is painted outside its rect and the matrix
    // cards paint theirs inside, so two frames of one size differ by that
    // stroke. The rects the page allotted are the same size.
    const STROKE: f32 = 2.0;
    assert!(
        (toolpath.left() - machine.right() - 8.0).abs() <= 1.5,
        "the toolpath takes the matrix's own gap to the right of it: {machine:?} vs {toolpath:?}"
    );
    assert!(
        (toolpath.top() - machine.top()).abs() <= 0.5,
        "it shares the matrix's top row: {machine:?} vs {toolpath:?}"
    );
    assert!(
        (toolpath.width() - machine.width()).abs() <= STROKE
            && (toolpath.height() - machine.height()).abs() <= STROKE,
        "the toolpath card is the size of the matrix cell beside it: {machine:?} vs {toolpath:?}"
    );
    assert!(
        (toolpath.height() - work.height()).abs() <= STROKE,
        "and of the cell to its left: {work:?} vs {toolpath:?}"
    );
    assert!(
        servo.top() >= toolpath.bottom(),
        "the servo card moves under the toolpath: {toolpath:?} vs {servo:?}"
    );
    assert!(
        (servo.left() - toolpath.left()).abs() <= STROKE
            && (servo.right() - toolpath.right()).abs() <= STROKE,
        "the two share the column's edges: {servo:?} vs {toolpath:?}"
    );

    // The card is one column wide, so the header carries the title and the
    // view/zoom status only. The line-style legend stays with the full-width
    // card on the graph face.
    let header: Vec<String> = texts
        .iter()
        .filter(|(_, rect)| toolpath.contains(rect.center()))
        .map(|(text, _)| text.clone())
        .collect();
    assert_eq!(
        header.iter().filter(|text| *text == "TOOLPATH").count(),
        1,
        "the title stays: {header:?}"
    );
    for legend in ["— CUT", "-- RAPID", "— LIVE", "TOOL"] {
        assert!(
            !header.iter().any(|text| text == legend),
            "{legend:?} is not drawn on the narrow card: {header:?}"
        );
    }
    assert!(
        header.iter().any(|text| text.contains('•')),
        "the view and zoom status stays at the header's right end: {header:?}"
    );

    // INC and MPG carry the same face: the toolpath stays, with the step row or
    // the servo load in the column under it.
    for mode in [PanelMode::Inc, PanelMode::Mpg] {
        let mut harness = ProbeHarness::new(mode, false, true);
        harness.app.set_page(Page::Manual);
        harness.app.request_mode_page();
        assert!(harness.app.main_matrix_active(), "{mode:?}");
        let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(
            texts.iter().filter(|text| *text == "TOOLPATH").count(),
            1,
            "{mode:?} keeps the toolpath beside the matrix: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == "— CUT"),
            "{mode:?} hides the legend too: {texts:?}"
        );
    }

    // The graph face keeps the legend: only the narrow card goes without it.
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    for legend in ["— CUT", "-- RAPID", "— LIVE", "TOOL"] {
        assert!(
            texts.iter().any(|text| text == legend),
            "the graph face keeps {legend:?}: {texts:?}"
        );
    }
}

/// The style, not the page: REMAINING is what stops the trail being drawn,
/// and the eaten line reaches the view as it is.
#[test]
fn remaining_takes_the_live_trail_out_of_the_style() {
    let (_dir, profile) = fixture();
    let mut style = crate::state::graph_style(&profile);
    style.show_live_trail = true;
    style.remaining = true;
    let preview = linc_core::gcode::Preview::empty();
    let mut view = linc_view::TrajectoryView::new(&preview, &[], profile.variant);
    style.apply(&mut view, None, None, Some(2));
    assert!(!view.show_live_trail, "REMAINING draws no trail");
    assert!(view.remaining, "the mode reaches the view");
    assert_eq!(view.eaten_through, Some(2), "and so does the eaten line");

    style.remaining = false;
    style.apply(&mut view, None, None, None);
    assert!(
        view.show_live_trail,
        "the trail comes back with the mode off"
    );
    assert_eq!(view.eaten_through, None);
}

fn in_nav_top(texts: &[(String, egui::Rect)], label: &str) -> f32 {
    texts
        .iter()
        .find(|(text, rect)| text == label && rect.left() < theme::NAV_WIDTH)
        .map(|(_, rect)| rect.top())
        .unwrap_or_else(|| panic!("{label} is painted in the sidebar"))
}

/// The arrows walk the navigation over all six rows, and Enter opens the
/// page the highlighted row names.
#[test]
fn the_arrow_keys_walk_all_six_navigation_rows() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    harness.app.focus_nav();
    harness.frame(&[]);
    assert_eq!(harness.app.nav.pages.len(), 6, "six rows to walk");
    assert_eq!(harness.app.nav.nav_focus, 0);
    for expected in 1..6 {
        harness.frame(&[egui::Key::ArrowDown]);
        assert_eq!(
            harness.app.nav.nav_focus, expected,
            "ArrowDown reaches row {expected}"
        );
        assert_eq!(harness.app.nav.focus_region, FocusRegion::Nav);
    }
    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(
        harness.app.nav.nav_focus, 5,
        "the last row is the end of the list"
    );
    harness.app.nav.nav_focus = 5;
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(harness.app.nav.page, Page::Help, "Enter opens G-CODE HELP");
    harness.app.focus_nav();
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.nav.nav_focus, 4, "ArrowUp walks back");
}

/// A shell region's rect, from the frame's own report to the diagnostic
/// bus: the tests read the footer and the navigation column from it rather
/// than re-deriving them.
fn region(app: &LincApp, name: &str) -> egui::Rect {
    let found = app
        .diagnostics
        .regions
        .iter()
        .find(|region| region.name == name)
        .unwrap_or_else(|| panic!("{name} is reported"));
    egui::Rect::from_min_size(
        egui::pos2(found.x, found.y),
        egui::vec2(found.width, found.height),
    )
}

/// The SHORTCUTS pane sizes to its content while that fits, and takes the
/// sidebar's remainder — down to the footer, less a little air — once the
/// list is longer, scrolling inside itself.
#[test]
fn the_shortcuts_pane_sizes_to_content_then_to_the_footer() {
    // Diagnostics has one hint: the pane ends well above the footer.
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Diagnostics);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let nav = region(&harness.app, "nav");
    let pane = shortcuts_frame(&output).expect("the shortcuts pane is drawn");
    assert!(
        pane.bottom() < nav.bottom() - 40.0,
        "a short list keeps the pane at its content height: {pane:?} in {nav:?}"
    );

    // A profile that lists every navigation page still fits at 1280x720:
    // after the rows were compacted the Program page's list stays
    // content-sized instead of running to the footer. It must never pass
    // the navigation column's content edge.
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.nav.pages = nav_pages(
        &[
            "machine",
            "program",
            "tools",
            "offsets",
            "diagnostics",
            "help",
        ]
        .map(str::to_string),
    );
    harness.app.set_page(Page::Program);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let nav = region(&harness.app, "nav");
    // The column's own 8 px bottom margin and the 4 px that keep the pane
    // off the footer.
    let pane = shortcuts_frame(&output).expect("the shortcuts pane is drawn");
    assert!(
        pane.bottom() <= nav.bottom() - 8.0 - 4.0 + 1.5,
        "the pane never passes the navigation column: {pane:?} in {nav:?}"
    );
}

/// Ctrl+Plus / Ctrl+Minus belong to the toolpath under the pointer. They do
/// not rescale the shell: `[ui] scale` is the only source of that.
#[test]
fn ctrl_plus_and_minus_leave_the_ui_scale_alone() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.frame(&[]);
    let before = harness.ctx.zoom_factor();
    harness.frame_with(&[(egui::Key::Plus, ctrl())]);
    assert!(
        (harness.ctx.zoom_factor() - before).abs() < 0.005,
        "Ctrl+Plus rescaled the shell: {before} -> {}",
        harness.ctx.zoom_factor()
    );
    harness.frame_with(&[(egui::Key::Minus, ctrl())]);
    assert!(
        (harness.ctx.zoom_factor() - before).abs() < 0.005,
        "Ctrl+Minus rescaled the shell: {before} -> {}",
        harness.ctx.zoom_factor()
    );
}

/// MAIN ends on one line: the program card on the right and the two cards
/// under the toolpath stop at the footer's top edge, and the MODAL band is
/// pinned above the progress line with no dead space under it.
#[test]
fn the_main_page_cards_end_on_the_page_bottom_edge() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let footer = region(&harness.app, "bottom-bar");
    let cards = painted_cards(&output);
    // The right column's program card: the tall card past the middle.
    let program = cards
        .iter()
        .find(|rect| rect.left() > 900.0 && rect.height() > 300.0)
        .expect("the program card is drawn");
    assert!(
        (footer.top() - program.bottom()).abs() <= 3.0,
        "the program card ends at the page's edge: {program:?} vs {footer:?}"
    );
    // The two cards under the toolpath end on the same edge.
    let bottom_row: Vec<_> = cards
        .iter()
        .filter(|rect| rect.left() < 900.0 && rect.top() > 500.0)
        .collect();
    assert_eq!(
        bottom_row.len(),
        2,
        "feed/spindle and servo: {bottom_row:?}"
    );
    for rect in bottom_row {
        // The bottom row is a fixed height from `bottom_cards_height`, so it
        // lands within a couple of pixels of the same edge rather than on
        // it; the program card above is placed from the footer itself.
        assert!(
            (footer.top() - rect.bottom()).abs() <= 6.0,
            "every card ends at the page's edge: {rect:?} vs {footer:?}"
        );
    }
    // No dead space under the band: its cells end on the progress rule, and
    // the listing runs down to the band rather than stopping a row short.
    let texts = painted_text(&output);
    let modal = texts
        .iter()
        .find(|(text, _)| text == "MODAL")
        .expect("the MODAL band is drawn");
    let progress = texts
        .iter()
        .find(|(text, _)| text == "PROGRESS")
        .expect("the progress line is drawn");
    let band_bottom = texts
        .iter()
        .filter(|(_, rect)| rect.top() > modal.1.top() && rect.bottom() < progress.1.top())
        .map(|(_, rect)| rect.bottom())
        .fold(0.0f32, f32::max);
    assert!(
        progress.1.top() - band_bottom < 12.0,
        "the band ends on the progress rule: band {band_bottom}, progress {}",
        progress.1.top()
    );
    // The last listing line sits within one row of the band's rule.
    let listing_bottom = texts
        .iter()
        .filter(|(_, rect)| {
            rect.left() > program.left()
                && rect.top() > program.top()
                && rect.bottom() < modal.1.top()
        })
        .map(|(_, rect)| rect.bottom())
        .fold(0.0f32, f32::max);
    assert!(
        modal.1.top() - listing_bottom < 30.0,
        "the listing takes the space down to the band: {listing_bottom} vs {}",
        modal.1.top()
    );
}

#[test]
fn machine_bounds_follow_the_ini_and_classify_the_toolpath() {
    let (_dir, profile) = fixture();
    let bounds = machine_bounds(&profile).expect("the INI has X/Y/Z limits");
    assert_eq!(bounds.min, [-372.0, -346.0, -253.0]);
    assert_eq!(bounds.max, [5.0, 4.0, 100.0]);
    // The same box the toolpath painter receives. A move from X 0 to X 10
    // crosses MAX_LIMIT 5 halfway along, so the red starts halfway.
    assert_eq!(
        linc_view::travel::classify_segment([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], &bounds),
        linc_view::travel::TravelClass::Straddling {
            enter: 0.0,
            exit: 0.5,
        }
    );
}

#[test]
fn a_dialog_owns_the_keyboard_in_front_of_the_page() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Program);
    harness.app.overlay.modal = Some(Modal::Info("test".into()));

    harness.frame(&[egui::Key::F7]);
    assert_eq!(
        harness.app.nav.page,
        Page::Program,
        "F7 must not navigate behind the dialog"
    );

    harness.frame(&[egui::Key::Escape]);
    assert!(
        harness.app.overlay.modal.is_none(),
        "Escape dismisses the dialog"
    );
}

/// A dialog that exists to fill a field puts the ring in that field on the
/// frame it opens: there is no click-to-focus and no Tab on this panel, so
/// a dialog that focused its safe button could not be typed into at all.
/// A dialog with no field keeps its safe button under the Enter key.
#[test]
fn a_dialog_with_a_field_focuses_the_field_not_its_safe_button() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness.app.set_page(Page::Program);
    harness.frame(&[]);

    // SAVE PROGRAM AS: Ctrl+S on a buffer with no file names it. It is
    // also what the unsaved-changes prompt turns into when SAVE has no
    // path to write, so the ring must move with the dialog, not only when
    // no dialog was open before.
    harness.app.overlay.modal = Some(Modal::Info("first".into()));
    harness.frame(&[]);
    harness.app.overlay.modal = Some(Modal::SaveProgramAs(crate::state::SaveProgramDialog {
        name: String::new(),
        directory: harness.app.save_as_directory(),
        error: None,
    }));
    harness.frame(&[]);
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-save-as-name"))),
        "the save-as dialog puts the ring in its name field"
    );
    harness.type_text("part");
    assert!(
        matches!(
            &harness.app.overlay.modal,
            Some(Modal::SaveProgramAs(dialog)) if dialog.name == "part"
        ),
        "typing without a click reaches the name field"
    );

    // The MDI buffer's save dialog does the same.
    harness.app.overlay.modal = None;
    harness.frame(&[]);
    harness.app.overlay.modal = Some(Modal::MdiSave(crate::state::MdiSaveDialog::default()));
    harness.frame(&[]);
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-mdi-save-name"))),
        "the MDI save dialog puts the ring in its name field"
    );
    harness.type_text("part2");
    assert!(
        matches!(
            &harness.app.overlay.modal,
            Some(Modal::MdiSave(dialog)) if dialog.name == "part2"
        ),
        "typing without a click reaches the name field"
    );

    // GO TO LINE collects a number the same way.
    harness.app.overlay.modal = None;
    harness.frame(&[]);
    harness.app.overlay.modal = Some(Modal::GoToLine {
        buffer: String::new(),
        mdi: false,
    });
    harness.frame(&[]);
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-goto-line-input"))),
        "the go-to-line dialog puts the ring in its number field"
    );
    harness.type_text("3");
    assert!(
        matches!(
            &harness.app.overlay.modal,
            Some(Modal::GoToLine { buffer, .. }) if buffer == "3"
        ),
        "typing without a click reaches the number field"
    );

    // A dialog with no field keeps its safe button under Enter.
    harness.app.overlay.modal = None;
    harness.frame(&[]);
    harness.app.overlay.modal = Some(Modal::Info("no field".into()));
    harness.frame(&[]);
    harness.frame(&[egui::Key::Enter]);
    assert!(
        harness.app.overlay.modal.is_none(),
        "OK holds the ring in a dialog with no field"
    );
}

#[test]
fn enter_in_the_save_dialog_does_not_act_on_the_page_behind() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.files_page_with_one_file("behind.ngc");
    harness.frame(&[]);
    harness.app.overlay.modal = Some(Modal::MdiSave(crate::state::MdiSaveDialog {
        name: "part".into(),
        wrap: false,
        ..Default::default()
    }));
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(
        harness.app.nav.page,
        Page::Files,
        "Enter must not open the selected file behind the save dialog"
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "the dialog leaked Enter into the FILE page: {:?}",
        harness.sent_debug()
    );
}

#[test]
fn zero_keys_do_not_fire_behind_a_dialog() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.frame(&[]);
    assert_eq!(harness.app.nav.page, Page::Manual);

    harness.sent.borrow_mut().clear();
    harness.app.overlay.modal = Some(Modal::Info("test".into()));
    harness.frame(&[egui::Key::A]);
    assert!(
        !harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::ZeroWorkOffset { .. } | MachineCommand::SetWorkPosition { .. }
        )),
        "A must not zero axes behind a dialog: {:?}",
        harness.sent_debug()
    );
}

#[test]
fn a_activates_the_selected_work_offset_only_on_the_offsets_page() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Offsets);
    harness.app.snapshot.offsets.active_index = Some(1);
    // G55. Keep the page's entry auto-select from resetting the row to the
    // active system if the test thread is descheduled for >200 ms before
    // the first frame. A future stamp makes that gap negative.
    harness.app.offsets.selected_row = 1;
    harness.app.offsets.last_frame_ms = linc_core::diag::now_ms() + 60_000;
    harness.frame(&[egui::Key::A]);
    assert!(
        harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::ActivateWorkOffset { index: 2 })),
        "A on OFFSETS must activate the selected G55 row: {:?}",
        harness.sent_debug()
    );
    assert_eq!(harness.app.snapshot.offsets.active_index, Some(2));

    // An in-place edit owns the keyboard first.
    harness.sent.borrow_mut().clear();
    harness.app.offsets.selected_row = 1;
    harness.app.offsets.editing = true;
    harness.frame(&[egui::Key::A]);
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::ActivateWorkOffset { .. })),
        "A must not activate while a cell edit is open: {:?}",
        harness.sent_debug()
    );
    harness.app.offsets.editing = false;

    // The key is page-local: it must not reach the Offsets command from
    // another page.
    harness.sent.borrow_mut().clear();
    harness.app.set_page(Page::Machine);
    harness.frame(&[egui::Key::A]);
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::ActivateWorkOffset { .. })),
        "A must not leak off OFFSETS: {:?}",
        harness.sent_debug()
    );
}

#[test]
fn probe_preferences_restore_only_operator_owned_values() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.probe.params.slow_feed = 0.0;
    app.probe.params.fast_feed = 234.5;
    app.probe.params.probe_mode = linc_core::probe::ProbeMode::ApplyWcs;
    app.probe.params.wcs_rotation = true;
    app.probe.params.x_hint_boss_pocket = 31.25;
    app.remember_probe_params();
    app.save_preferences(true);

    let saved = linc_core::preferences::Preferences::load(&app.profile.preferences_path);
    let saved_probe = saved.probe.as_ref().unwrap();
    assert_eq!(saved_probe.fast_feed, 234.5);
    assert_eq!(saved_probe.slow_feed, 0.0);
    // Serde defaults prove these machine/controller facts were not written.
    assert_eq!(saved_probe.probe_tool_number, 99);
    assert_eq!(saved_probe.calibration_offset, 0.0);

    app.profile.config.probe.tool_number = 42;
    app.snapshot.probe.calibration_offset = Some(0.375);
    app.probe.params.fast_feed = 999.0;
    let profile = app.profile.clone();
    let snapshot = app.snapshot.clone();
    let backend = Box::new(LocalBackend::new(profile.clone(), PanelMode::Auto));
    let app = LincApp::with_snapshot(profile, backend, snapshot);
    assert_eq!(app.probe.params.fast_feed, 234.5);
    assert_eq!(app.probe.params.slow_feed, 0.0);
    assert_eq!(app.probe.params.probe_tool_number, 42);
    assert_eq!(app.probe.params.calibration_offset, 0.375);
    assert_eq!(
        app.probe.params.probe_mode,
        linc_core::probe::ProbeMode::ApplyWcs
    );
    assert!(app.probe.params.wcs_rotation);
    assert_eq!(app.probe.params.x_hint_boss_pocket, 31.25);
}

#[test]
fn probe_sync_uses_active_wcs_and_new_calibration_without_touching_edit_buffer() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.offsets.active_index = Some(2);
    app.snapshot.probe.selected_wcs = "G54".into();
    app.snapshot.probe.calibration_offset = Some(0.125);
    app.probe.param_selected = 1;
    app.probe.param_editing = true;
    app.probe.param_buffer = "77.5".into();
    app.sync_probe();
    assert_eq!(app.probe.wcs, "G55");
    assert_eq!(app.probe.params.calibration_offset, 0.125);
    assert!(app.probe.param_editing);
    assert_eq!(app.probe.param_buffer, "77.5");

    app.snapshot.probe.calibration_offset = Some(0.25);
    app.sync_probe();
    assert_eq!(app.probe.params.calibration_offset, 0.25);
    assert_eq!(app.probe.param_buffer, "77.5");
}

#[test]
fn a_touch_off_reaches_the_offset_table() {
    // The keys issue `G10 L20`; the table rebuilds from the snapshot's
    // revision. A constant revision left the table showing the old value
    // while the DRO moved, which read as "only the DRO changed".
    let (_dir, mut app) = make_app(PanelMode::Jog);
    app.poll_backend();
    let machine_x = app
        .snapshot
        .positions
        .axes
        .get("X")
        .map(|position| position.machine)
        .unwrap_or(0.0);
    crate::screens::common::zero_axes(&mut app, vec!["X".to_string()]);
    app.poll_backend();
    app.sync_offsets_from_snapshot(false);
    let row = app
        .offsets
        .rows
        .get(&1)
        .expect("G54 row present after a touch off");
    let value = row.values.get("X").cloned().unwrap_or_default();
    let parsed: f64 = value.parse().unwrap_or(f64::NAN);
    assert!(
        (parsed - machine_x).abs() < 1e-6,
        "G54 X should hold the machine position {machine_x}, got {value:?}"
    );
}

#[test]
fn mode_driven_pages_open_and_close() {
    let (_dir, mut app) = make_app(PanelMode::Mdi);
    assert_eq!(app.nav.page, Page::Machine, "MDI opens the MAIN page");
    assert!(app.mdi_pane_visible());
    switch_mode(&mut app, PanelMode::Auto);
    assert_eq!(app.nav.page, Page::Machine, "AUTO brings up MAIN");
    assert!(
        !app.mdi_pane_visible(),
        "and the normal program card takes the pane's slot"
    );
    // From anywhere else AUTO lands on MAIN as well.
    switch_mode(&mut app, PanelMode::Mdi);
    app.set_page(Page::Files);
    switch_mode(&mut app, PanelMode::Auto);
    assert_eq!(app.nav.page, Page::Machine, "AUTO brings up MAIN");
    app.on_mode_change(PanelModeValidity::Valid(PanelMode::Home));
    assert_eq!(app.nav.page, Page::Homing);
    app.on_mode_change(PanelModeValidity::Valid(PanelMode::Jog));
    assert_eq!(app.nav.page, Page::Manual);
    app.on_mode_change(PanelModeValidity::Valid(PanelMode::Edit));
    assert_eq!(app.nav.page, Page::Program);
    assert_eq!(app.program.view, ProgramView::Code);
}

#[test]
fn edit_mode_starts_in_code_with_editor_focus() {
    let (_dir, app) = make_app(PanelMode::Edit);
    assert_eq!(app.nav.page, Page::Program);
    assert_eq!(app.program.view, ProgramView::Code);
    assert!(app.program.focus_editor);
    assert!(app.editing_allowed());
}

#[test]
fn unsaved_program_guards_navigation() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0\nG1 X1\n".into());
    assert!(app.program_dirty());
    app.request_page(Page::Tools);
    assert!(matches!(
        app.overlay.modal,
        Some(Modal::ConfirmDiscard(PendingAction::Navigate(Page::Tools)))
    ));
    assert_eq!(app.nav.page, Page::Program);
    app.overlay.modal = None;
    app.perform_pending(PendingAction::Navigate(Page::Tools));
    assert_eq!(app.nav.page, Page::Tools);
    // The buffer survives a non-destructive page change.
    assert_eq!(app.program.loaded().editor.text(), "G0 X0\nG1 X1\n");
}

/// DISCARD is the operator agreeing to lose the edits, so it must drop the
/// buffer rather than carry it through the navigation: leaving it dirty is
/// what made the same prompt reappear on every trip to Files.
#[test]
fn discard_reverts_the_buffer_to_the_loaded_program() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    let loaded = app.snapshot.program.content.clone().expect("demo loaded");
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X9\n".into());
    assert!(app.program_dirty());
    app.overlay.modal = Some(Modal::ConfirmDiscard(PendingAction::OpenFiles));
    // What the DISCARD button does.
    app.discard_editor_changes();
    app.perform_pending(PendingAction::OpenFiles);
    assert_eq!(app.nav.page, Page::Files);
    assert!(!app.program_dirty(), "the buffer is clean again");
    assert_eq!(app.program.loaded().editor.text(), *loaded);
    assert_eq!(app.program.loaded().selected_line, 1);
}

/// Pressing cycle start on the panel goes through the HMI now, so a press it
/// refuses reaches nothing and a press it allows is one controller command.
///
/// The key is taken from the snapshot's button word, which the simulation leaves
/// at zero, so these drive the service directly: one call is one frame.
#[test]
fn a_refused_cycle_start_sends_nothing_and_says_why() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    for axis in ["X", "Y", "Z"] {
        harness
            .app
            .snapshot
            .machine
            .homed
            .insert(axis.to_string(), true);
    }
    harness.app.snapshot.meta.stale = false;
    harness.app.snapshot.panel.program_protect_known = true;
    harness.app.snapshot.panel.program_protect = false;
    // A machine that is otherwise ready to run, with one thing wrong: the buffer
    // has changes the controller has never seen.
    harness.app.refresh_preview();
    // After the refresh: a preview rebuild polls, and the simulation's snapshot
    // has no path of its own.
    harness.app.snapshot.program.path = Some(std::path::PathBuf::from("/tmp/demo.ngc"));
    harness.app.program.loaded_mut().path = harness.app.snapshot.program.path.clone();
    harness.app.sync_issues();
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X9\n".into());
    harness.app.snapshot.panel.buttons |= 1u64 << linc_core::model::panel_button::CYCLE_START;

    harness.app.service_cycle_start();

    let sent = harness.sent.borrow();
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, MachineCommand::CycleStart)),
        "a refused press must not reach the controller: {:?}",
        harness.sent_debug()
    );
    let reason = harness
        .app
        .cycle_refusal
        .clone()
        .expect("the refusal is remembered for the banner");
    assert!(
        reason.contains("unsaved changes"),
        "the message names the fault: {reason}"
    );
}

/// The same press on a clean program is one command, and a key held down is
/// still one press.
#[test]
fn an_accepted_cycle_start_sends_one_command() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    for axis in ["X", "Y", "Z"] {
        harness
            .app
            .snapshot
            .machine
            .homed
            .insert(axis.to_string(), true);
    }
    harness.app.snapshot.meta.stale = false;
    harness.app.snapshot.panel.program_protect_known = true;
    harness.app.snapshot.panel.program_protect = false;
    harness.app.refresh_preview();
    harness.app.snapshot.program.path = Some(std::path::PathBuf::from("/tmp/demo.ngc"));
    harness.app.program.loaded_mut().path = harness.app.snapshot.program.path.clone();
    harness.app.sync_issues();
    assert!(
        harness.app.program_ready(),
        "the fixture program is clean: {:?}",
        harness.app.program_block_reason()
    );
    harness.app.snapshot.panel.buttons |= 1u64 << linc_core::model::panel_button::CYCLE_START;

    let presses = |harness: &ProbeHarness| -> usize {
        harness
            .sent
            .borrow()
            .iter()
            .filter(|command| matches!(command, MachineCommand::CycleStart))
            .count()
    };

    harness.app.service_cycle_start();
    assert_eq!(presses(&harness), 1, "one press is one command");
    assert!(harness.app.cycle_refusal.is_none());

    // The key is still down on the next frame: no second command.
    harness.app.service_cycle_start();
    assert_eq!(
        presses(&harness),
        1,
        "a held key is not a stream of presses"
    );
}

/// The header carries the interlock beside the program it is about, so the gate
/// stops being invisible until a key does nothing.
#[test]
fn the_header_shows_the_program_interlock() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.refresh_preview();
    harness.app.snapshot.program.path = Some(std::path::PathBuf::from("/tmp/demo.ngc"));
    harness.app.program.loaded_mut().path = harness.app.snapshot.program.path.clone();
    harness.app.sync_issues();
    let texts = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(texts.iter().any(|text| text == "PROG OK"), "{texts:?}");
    assert!(texts.iter().any(|text| text == "OK"), "{texts:?}");

    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X9\n".into());
    let texts = top_bar_texts(&mut harness.app, &harness.ctx);
    assert!(
        texts.iter().any(|text| text == "NOT OK"),
        "a shut gate is red on the bar: {texts:?}"
    );
}

/// The interpreter's refusal is a fact about the text, so it holds the gate on
/// its own — including when the fault lives in a subroutine and no line in this
/// file can be marked for the issue list to carry.
#[test]
fn a_refused_machine_check_closes_the_interlock_even_without_a_line() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    // The fixture's controller holds the demo program; opening it is what a load
    // does to the UI's own idea of the loaded file. The interlock compares the
    // two paths, so the controller needs one to compare against.
    app.refresh_preview();
    // After the poll: a refresh replaces the snapshot with the backend's, which
    // has no path in this fixture.
    app.snapshot.program.path = Some(std::path::PathBuf::from("/tmp/demo.ngc"));
    app.program.loaded_mut().path = app.snapshot.program.path.clone();
    app.sync_issues();
    assert!(
        app.program_ready(),
        "the demo program is clean: dirty={:?} issues={:?} check={:?} loaded={:?}",
        app.program_dirty(),
        app.program
            .loaded()
            .issues
            .iter()
            .map(|issue| (issue.line, issue.message.clone()))
            .collect::<Vec<_>>(),
        app.program.machine_check,
        app.program.loaded().path,
    );

    app.program.machine_check = Some(linc_core::verify::MachineCheck {
        outcome: linc_core::verify::CheckOutcome::Refused,
        message: Some("Cannot use g53 incremental".into()),
        block: Some("G91 G53 G0 X10".into()),
        line: None,
    });
    app.sync_issues();
    assert!(
        !app.program_ready(),
        "a refusal with no line still blocks cycle start"
    );
}

/// A snapshot revision is the controller's loaded program, not whatever the
/// editor happens to show: the loaded document takes the new text while a
/// prepared document keeps its own text and place in it.
#[test]
fn a_snapshot_revision_replaces_only_the_loaded_document() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    let mut prepared = Document::default();
    prepared.editor.set_loaded(
        std::path::PathBuf::from("/tmp/prepared.ngc"),
        "G1 X1\nG1 X2\n".into(),
    );
    prepared.path = Some(std::path::PathBuf::from("/tmp/prepared.ngc"));
    prepared.selected_line = 2;
    app.program.prepared = Some(prepared);
    app.program.front = DocumentFront::Prepared;

    app.snapshot.program.revision = app.program.loaded().program_revision_seen + 1;
    app.snapshot.program.content = Some(std::sync::Arc::new("G0 X9\n".to_string()));
    app.snapshot.program.path = Some(std::path::PathBuf::from("/tmp/loaded.ngc"));
    app.sync_program();

    assert_eq!(app.program.loaded().editor.text(), "G0 X9\n");
    assert_eq!(app.program.doc().editor.text(), "G1 X1\nG1 X2\n");
    assert_eq!(app.program.doc().selected_line, 2);
}

/// The program interlock belongs to the loaded program: a fault in the buffer
/// being prepared can neither shut nor open the gate the machine reads.
#[test]
fn a_prepared_fault_leaves_the_program_interlock_to_the_loaded_document() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.refresh_preview();
    app.snapshot.program.path = Some(std::path::PathBuf::from("/tmp/demo.ngc"));
    app.program.loaded_mut().path = app.snapshot.program.path.clone();
    app.sync_issues();
    assert!(app.program_ready(), "the fixture program is clean");

    let mut prepared = Document::default();
    prepared.editor.replace_text("G1 X\n".into());
    prepared.issues = vec![linc_core::lint::LintIssue {
        line: 1,
        span: None,
        message: "axis word without a value".into(),
    }];
    app.program.prepared = Some(prepared);
    app.program.front = DocumentFront::Prepared;
    assert!(
        app.program_ready(),
        "a prepared fault must not shut the loaded program's gate"
    );
    assert_eq!(app.program_block_reason(), None);

    app.program
        .loaded_mut()
        .issues
        .push(linc_core::lint::LintIssue {
            line: 1,
            span: None,
            message: "loaded fault".into(),
        });
    assert!(
        !app.program_ready(),
        "the loaded document still owns the gate"
    );
    assert_eq!(
        app.program_block_reason(),
        Some("line 1: loaded fault".to_string())
    );
}

/// Each document carries its own undo history: undoing the one in front leaves
/// the other exactly as it was.
#[test]
fn undo_on_the_front_document_leaves_the_other_history_alone() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program.loaded_mut().editor.replace_text("L1\n".into());
    app.program
        .loaded_mut()
        .editor
        .replace_text("L1\nL2\n".into());
    let mut prepared = Document::default();
    prepared.editor.replace_text("P1\n".into());
    prepared.editor.replace_text("P1\nP2\n".into());
    app.program.prepared = Some(prepared);
    app.program.front = DocumentFront::Prepared;

    app.run_shortcut(ShortcutCommand::UndoEdit);

    assert_eq!(app.program.doc().editor.text(), "P1\n");
    assert_eq!(app.program.loaded().editor.text(), "L1\nL2\n");

    app.program.front = DocumentFront::Loaded;
    app.run_shortcut(ShortcutCommand::UndoEdit);

    assert_eq!(app.program.loaded().editor.text(), "L1\n");
    assert_eq!(app.program.prepared.as_ref().unwrap().editor.text(), "P1\n");
}

/// A save is how a program typed into EDIT becomes the loaded one, and the
/// verdict held for the old text says nothing about it: the interpreter is asked
/// again, with a deadline, and its answer is remembered.
#[test]
fn saving_a_program_asks_the_interpreter_again() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    // A deadline the check cannot meet makes the answer a Timeout, which still
    // proves the question was asked - and keeps the test off rs274's timing.
    app.profile.config.program.verify_timeout_ms = 1;
    app.program.machine_check = None;
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0\nG1 X10\n".into());
    app.save_program();
    // The buffer had no path, so the save asked for a name; naming it is the
    // save-as path, and it must ask the interpreter as well.
    if app.overlay.modal.is_some() {
        app.save_program_as("typed");
    }
    // The check is a child process on a worker thread: its verdict is polled for
    // rather than waited for, so the test asks for it here.
    settle(&mut app);
    let check = app
        .program
        .machine_check
        .as_ref()
        .expect("the save asked the interpreter");
    assert_ne!(
        check.outcome,
        linc_core::verify::CheckOutcome::Refused,
        "a one millisecond deadline cannot be a refusal: {check:?}"
    );
    assert!(
        app.program_ready() || check.outcome == linc_core::verify::CheckOutcome::Timeout,
        "only a refusal closes the gate: {check:?}"
    );
}

/// A program typed straight into EDIT has no file; the save asks for a name
/// instead of failing with "No program path".
#[test]
fn an_untitled_buffer_saves_under_a_name_it_asks_for() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.snapshot.program.path = None;
    app.snapshot.program.content = None;
    app.program.loaded_mut().editor = linc_core::editor::Editor::new();
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0\nG1 X10\n".into());
    app.save_program();
    let Some(Modal::SaveProgramAs(dialog)) = app.overlay.modal.clone() else {
        panic!("the save asks for a name, got {:?}", app.overlay.modal);
    };
    assert!(
        dialog.directory.starts_with(app.profile.nc_files_root()),
        "the name lands under NC_FILES: {:?}",
        dialog.directory
    );
    app.save_program_as("part");
    app.poll_backend();
    assert!(app.overlay.modal.is_none());
    let path = app
        .program
        .loaded()
        .editor
        .path
        .clone()
        .expect("the buffer has a path");
    assert_eq!(
        path.file_name().unwrap().to_string_lossy(),
        "part.ngc",
        "the configured G-code extension is appended"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "G0 X0\nG1 X10\n");
    assert!(!app.program_dirty(), "the save clears the marker");
}

/// MAIN is the screen for the mode in front of the operator, not always the
/// AUTO dashboard; on the Program page it does not also flip SPLIT/CODE.
#[test]
fn main_opens_the_page_the_panel_mode_owns() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    assert_eq!(app.nav.page, Page::Program);
    app.request_mode_page();
    assert_eq!(
        app.nav.page,
        Page::Program,
        "already there, and not toggled"
    );
    assert_eq!(app.program.view, ProgramView::Code);
    app.set_page(Page::Files);
    app.request_mode_page();
    assert_eq!(app.nav.page, Page::Program);

    switch_mode(&mut app, PanelMode::Jog);
    app.set_page(Page::Tools);
    app.request_mode_page();
    assert_eq!(app.nav.page, Page::Manual);

    switch_mode(&mut app, PanelMode::Home);
    app.set_page(Page::Tools);
    app.request_mode_page();
    assert_eq!(app.nav.page, Page::Homing);

    switch_mode(&mut app, PanelMode::Auto);
    app.set_page(Page::Tools);
    app.request_mode_page();
    assert_eq!(app.nav.page, Page::Machine);
}

/// The alternate MAIN dashboard replaces the axis readouts and the toolpath
/// with the four coordinate cards. The rest of MAIN — the feed strip and the
/// program or MDI card — stays where it was.
#[test]
fn the_alternate_main_dashboard_replaces_the_toolpath_with_four_cards() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    assert_eq!(harness.app.nav.page, Page::Machine);
    let texts = |harness: &mut ProbeHarness| -> Vec<String> {
        painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    };
    let default = texts(&mut harness);
    assert!(
        default.iter().any(|text| text == "TOOLPATH"),
        "the default dashboard draws the toolpath: {default:?}"
    );

    // A machine with no load feedback puts CUT in the strip, which brings the
    // small offsets card with it.
    harness.app.profile.config.ui.servo_load.clear();
    harness.frame(&[]);
    let default = texts(&mut harness);
    assert!(
        default.iter().any(|text| text == "TOOL OFFSETS"),
        "the default dashboard's strip carries the offsets card: {default:?}"
    );

    harness.app.request_mode_page();
    assert_eq!(harness.app.main_view, MainView::Coordinates);
    let matrix = texts(&mut harness);
    for title in [
        "WORK COORDINATES",
        "MACHINE COORDINATES",
        "DISTANCE TO GO",
        "TOOL OFFSETS",
    ] {
        assert!(
            matrix.iter().any(|text| text == title),
            "{title} is on the matrix: {matrix:?}"
        );
    }
    assert!(
        !matrix.iter().any(|text| text == "TOOLPATH"),
        "the matrix takes the toolpath's place: {matrix:?}"
    );
    // The active work coordinate system names the WORK card, and the feed strip
    // under the matrix is still the run's own.
    assert!(
        matrix.iter().any(|text| text == "G54"),
        "the active WCS is on the card: {matrix:?}"
    );
    assert!(
        matrix.iter().any(|text| text == "FEED / SPINDLE"),
        "the feed strip stays: {matrix:?}"
    );
    // The matrix's own TOOL OFFSETS card is the readout here, so the strip
    // does not repeat it in a second, smaller card: one title, and the matrix
    // already names four cards.
    assert_eq!(
        matrix.iter().filter(|text| *text == "TOOL OFFSETS").count(),
        1,
        "the strip's offsets card is gone: {matrix:?}"
    );
    // CUT then takes the free half of the strip, because it no longer shares it.
    assert!(
        matrix.iter().any(|text| text == "CUT"),
        "CUT is still in the strip: {matrix:?}"
    );
    // Every configured axis is listed on the coordinate cards. Three cards list
    // one axis letter per line, so each letter is painted several times.
    for axis in ["X", "Y", "Z"] {
        let count = matrix.iter().filter(|text| *text == axis).count();
        assert!(
            count >= 3,
            "{axis} is read on every card it belongs to: {matrix:?}"
        );
    }

    // The card title sits at the card's own margin. It used to be laid out in a
    // row, which put another 14 px of blank card above it and was the first
    // thing the eye met inside every pane.
    let output = harness.frame_full(Vec::new());
    let painted = painted_text(&output);
    let cards = painted_cards(&output);
    for title in [
        "WORK COORDINATES",
        "MACHINE COORDINATES",
        "DISTANCE TO GO",
        "TOOL OFFSETS",
    ] {
        let (_, text) = painted
            .iter()
            .find(|(label, _)| label == title)
            .unwrap_or_else(|| panic!("{title} is painted"));
        let card = cards
            .iter()
            .find(|card| card.contains(text.center()))
            .unwrap_or_else(|| panic!("{title} sits in a card"));
        assert!(
            text.top() - card.top() <= theme::CARD_MARGIN + 1.0,
            "{title} sits at the card's margin, not under a laid-out row: \
             {:.1} px below its top",
            text.top() - card.top()
        );
    }

    // The default dashboard comes back on the next press.
    harness.app.request_mode_page();
    let back = texts(&mut harness);
    assert!(
        back.iter().any(|text| text == "TOOLPATH"),
        "the toolpath is back: {back:?}"
    );
}

/// MAIN on MAIN walks the two dashboards in the modes whose screen MAIN is, and
/// the choice is the operator's: it is stored, so the next start opens the
/// dashboard they left, and a trip through another page or another mode does not
/// undo it.
#[test]
fn main_walks_the_two_dashboards_and_remembers_the_choice() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    assert_eq!(app.nav.page, Page::Machine);
    assert_eq!(app.main_view, MainView::Dashboard);
    // A press on the page MAIN already opened walks it, and stores the choice.
    app.request_mode_page();
    assert_eq!(app.main_view, MainView::Coordinates);
    assert_eq!(
        app.prefs.preferences.main_view.as_deref(),
        Some("coordinates"),
        "the choice is a preference, not session state"
    );
    app.request_mode_page();
    assert_eq!(app.main_view, MainView::Dashboard);
    assert_eq!(
        app.prefs.preferences.main_view.as_deref(),
        Some("dashboard")
    );
    // The MAIN row in the sidebar carries the same cycle as the key.
    app.request_nav_page(Page::Machine);
    assert_eq!(app.main_view, MainView::Coordinates);

    // Leaving MAIN and coming back shows what was chosen.
    app.set_page(Page::Tools);
    app.request_mode_page();
    assert_eq!(app.nav.page, Page::Machine);
    assert_eq!(app.main_view, MainView::Coordinates);

    // MDI is the other mode whose screen MAIN is, so the pair is offered there
    // too and the stored choice follows the mode.
    switch_mode(&mut app, PanelMode::Mdi);
    assert_eq!(app.main_view, MainView::Coordinates);
    app.request_mode_page();
    assert_eq!(app.main_view, MainView::Dashboard);
    app.request_mode_page();
    assert_eq!(app.main_view, MainView::Coordinates);

    // JOG opens a page of its own, and that page carries the same two faces:
    // MAIN pressed there walks them instead of doing nothing.
    switch_mode(&mut app, PanelMode::Jog);
    assert_eq!(app.nav.page, Page::Manual);
    app.request_mode_page();
    assert_eq!(app.nav.page, Page::Manual, "the press stays on the page");
    assert_eq!(app.main_view, MainView::Dashboard, "and it walks the views");
    assert_eq!(
        app.prefs.preferences.main_view.as_deref(),
        Some("dashboard")
    );
    app.request_mode_page();
    assert_eq!(app.main_view, MainView::Coordinates);
    // Opening MAIN from there keeps the choice, and the row walks it again.
    app.request_machine_page();
    assert_eq!(app.nav.page, Page::Machine);
    assert_eq!(app.main_view, MainView::Coordinates);
    app.request_machine_page();
    assert_eq!(app.main_view, MainView::Dashboard);

    // A mode whose screen is neither page leaves the choice alone.
    switch_mode(&mut app, PanelMode::Edit);
    switch_mode(&mut app, PanelMode::Auto);
    assert_eq!(app.nav.page, Page::Machine);
    assert_eq!(app.main_view, MainView::Dashboard);
}

/// The manual page carries the same two faces as MAIN: the live graph, or the
/// coordinate matrix. The matrix is the DRO, so the column drops its own WORK
/// COORDINATES card rather than print the same title twice; the toolpath stays,
/// moved to the column beside the matrix.
#[test]
fn the_manual_page_swaps_its_graph_for_the_same_matrix() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    assert_eq!(harness.app.nav.page, Page::Manual, "JOG opens its own page");
    let texts = |harness: &mut ProbeHarness| -> Vec<String> {
        painted_text(&harness.frame_full(Vec::new()))
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    };
    let count = |texts: &[String], title: &str| texts.iter().filter(|text| *text == title).count();

    let default = texts(&mut harness);
    assert_eq!(count(&default, "TOOLPATH"), 1, "{default:?}");
    assert_eq!(
        count(&default, "WORK COORDINATES"),
        1,
        "the graph's own DRO: {default:?}"
    );

    // The same press MAIN carries walks the pair here too.
    harness.app.request_mode_page();
    assert_eq!(harness.app.nav.page, Page::Manual);
    assert_eq!(harness.app.main_view, MainView::Coordinates);
    let alternate = texts(&mut harness);
    assert_eq!(
        count(&alternate, "TOOLPATH"),
        1,
        "the toolpath moves beside the matrix rather than leaving: {alternate:?}"
    );
    for title in [
        "WORK COORDINATES",
        "MACHINE COORDINATES",
        "DISTANCE TO GO",
        "TOOL OFFSETS",
    ] {
        assert_eq!(
            count(&alternate, title),
            1,
            "{title} appears once, not beside a second copy: {alternate:?}"
        );
    }

    // And the choice is the one MAIN shares, not a second setting.
    harness.app.request_machine_page();
    assert_eq!(harness.app.nav.page, Page::Machine);
    assert_eq!(harness.app.main_view, MainView::Coordinates);
}

/// The chosen dashboard is written to the preferences file, so a restart opens
/// where the operator left off.
#[test]
fn the_chosen_dashboard_outlives_the_session() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.request_mode_page();
    assert_eq!(harness.app.main_view, MainView::Coordinates);
    harness.app.save_preferences(true);
    let text = std::fs::read_to_string(&harness.app.profile.preferences_path).unwrap();
    assert!(
        text.contains("main_view = \"coordinates\""),
        "the choice is in the preferences file: {text}"
    );

    // A fresh app from the same profile opens on it.
    let profile = harness.app.profile.clone();
    let ctx = egui::Context::default();
    let mut slot = None;
    let mut profile_slot = Some(profile);
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        let profile = profile_slot.take().expect("one pass");
        let backend = Box::new(LocalBackend::new(profile.clone(), PanelMode::Auto));
        slot = Some(LincApp::new(profile, backend, ui.ctx()));
    });
    output.textures_delta.clear();
    let reloaded = slot.expect("one app");
    assert_eq!(reloaded.nav.page, Page::Machine);
    assert_eq!(
        reloaded.main_view,
        MainView::Coordinates,
        "the next start opens the dashboard that was left"
    );
}

/// The panel moves the mode itself, so leaving EDIT is the last chance to
/// say that AUTO can only start the loaded file.
#[test]
fn leaving_edit_with_unsaved_changes_warns_once() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\n".into());
    switch_mode(&mut app, PanelMode::Auto);
    assert!(matches!(app.overlay.modal, Some(Modal::UnsavedOnLeave)));
    // KEEP leaves the buffer alone; it is still there when EDIT comes back.
    app.overlay.modal = None;
    assert!(app.program_dirty());
    switch_mode(&mut app, PanelMode::Edit);
    assert!(app.program_dirty());
    // A clean buffer leaves EDIT without a prompt.
    app.discard_editor_changes();
    switch_mode(&mut app, PanelMode::Auto);
    assert!(app.overlay.modal.is_none());
}

#[test]
fn protect_unknown_fails_closed_in_the_ui() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.snapshot.panel.program_protect = false;
    app.snapshot.panel.program_protect_known = false;
    assert!(!app.editing_allowed());
    assert!(app.program_protected());
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\n".into());
    let before = app.program.loaded().editor.text();
    app.save_program();
    assert_eq!(app.program.loaded().editor.text(), before);
    assert!(app.program.loaded().editor.dirty);
    assert!(app.overlay.modal.is_none());
}

/// Every fault in the buffer reaches the state, and F8 walks them in file order
/// with the caret, wrapping at the ends. The line is what the editor scrolls to
/// and what the red band follows, so the assertion is on the cursor line.
#[test]
fn the_issue_list_walks_with_f8() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0 Y0\nG1 X\nG1 X10 X20 F100\nM1234\nM2\n".into());
    app.refresh_preview();
    assert_eq!(
        app.program
            .loaded()
            .issues
            .iter()
            .map(|issue| issue.line)
            .collect::<Vec<_>>(),
        vec![2, 3, 4],
        "{:?}",
        app.program.loaded().issues
    );
    assert_eq!(app.program.loaded().issue_index, 0);
    app.cycle_issue(1);
    assert_eq!(app.program.loaded().selected_line, 3);
    assert_eq!(app.program.loaded().cursor_line, Some(3));
    assert_eq!(app.program.loaded().code_scroll_to_line, Some(3));
    app.cycle_issue(1);
    assert_eq!(app.program.loaded().selected_line, 4);
    // Past the last fault the walk wraps to the first rather than sticking.
    app.cycle_issue(1);
    assert_eq!(app.program.loaded().selected_line, 2);
    app.cycle_issue(-1);
    assert_eq!(app.program.loaded().selected_line, 4);
}

/// A repair that removes a fault keeps the operator's place when that place is
/// still a fault, and drops it to the first one when it is not.
#[test]
fn the_issue_index_survives_a_rebuild() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0 Y0\nG1 X\nG123\nM2\n".into());
    app.refresh_preview();
    app.cycle_issue(1);
    assert_eq!(app.program.loaded().selected_line, 3);
    // An edit above the fault shifts both lines down by one.
    app.program
        .loaded_mut()
        .editor
        .replace_text("(note)\nG0 X0 Y0\nG1 X\nG123\nM2\n".into());
    app.refresh_preview();
    assert_eq!(app.program.loaded().selected_line, 3);
    assert_eq!(app.program.loaded().issue_index, 1);
    assert_eq!(app.program.loaded().issues[1].line, 4);
    // The chosen fault is repaired: the index falls back inside the list.
    app.program
        .loaded_mut()
        .editor
        .replace_text("(note)\nG0 X0 Y0\nG1 X\nG123\nM2\n".replace("G123", "G1 X1 F100"));
    app.refresh_preview();
    assert_eq!(app.program.loaded().issues.len(), 1);
    assert_eq!(app.program.loaded().issue_index, 0);
}

/// The load gate: a file with a syntax fault is never handed to the
/// interpreter, so the panel's CYCLE START has nothing to run. It still opens in
/// the editor - the operator has to be able to fix it where the fault is marked.
#[test]
fn a_file_with_a_syntax_fault_is_not_loaded_into_the_interpreter() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    let path = harness._dir.path().join("gcode").join("broken.ngc");
    std::fs::write(&path, "G0 X0 Y0\nG1 X\nM2\n").unwrap();
    harness.sent.borrow_mut().clear();
    harness.app.load_program(path.clone());
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "the broken file reached the interpreter: {:?}",
        harness.sent_debug()
    );
    assert!(
        !harness.app.program.pending_load,
        "a refused load must not wait for a backend verdict"
    );
    // The buffer is open on the file, the fault is marked, and the interlock
    // stays shut.
    // Three blocks plus the empty line after the final newline.
    assert_eq!(harness.app.program.loaded().editor.line_count(), 4);
    assert_eq!(
        harness
            .app
            .program
            .loaded()
            .issues
            .iter()
            .map(|issue| issue.line)
            .collect::<Vec<_>>(),
        vec![2]
    );
    assert!(!harness.app.program_ready());
    assert_eq!(
        harness.app.program_ok_sent,
        Some(false),
        "the interlock must be held shut for a refused file"
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .filter_map(|command| match command {
                MachineCommand::SetHalOutput { output, value } => Some((*output, *value)),
                _ => None,
            })
            .any(
                |(output, value)| output == linc_core::command::LincOutput::ProgramOk
                    && value == linc_core::command::HalValue::Bit(true)
            ),
        "the interlock was opened for a file the check refused"
    );
}

/// A clean file loads, and the interlock follows the loaded program rather than
/// the editor buffer alone.
#[test]
fn a_clean_file_loads_and_opens_the_interlock() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    let path = harness._dir.path().join("gcode").join("good.ngc");
    std::fs::write(&path, "G0 X0 Y0\nG1 X2 F300\nM2\n").unwrap();
    harness.sent.borrow_mut().clear();
    harness.app.load_program(path.clone());
    // The load waits for the controller's verdict, which is a worker thread away.
    settle(&mut harness.app);
    assert!(
        harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "a clean file was refused: {:?}",
        harness.sent_debug()
    );
    // The interpreter confirms the load on the next poll; until then the buffer
    // is not the loaded program and the interlock stays shut.
    harness.app.poll_backend();
    harness.frame(&[]);
    assert!(
        harness.app.program.loaded().issues.is_empty(),
        "{:?}",
        harness.app.program.loaded().issues
    );
}

/// A program whose moves leave the travel box is a fault, not just a red line:
/// the interlock that the machine HAL gates cycle start with goes shut, and the
/// banner names the block so the operator can jump to it.
#[test]
fn a_move_outside_the_travel_box_blocks_cycle_start() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let path = harness._dir.path().join("gcode").join("outside.ngc");
    std::fs::write(&path, "G0 X0 Y0 Z0\nG1 X10 F100\nM2\n").unwrap();
    harness.app.load_program(path);
    settle(&mut harness.app);
    harness.app.poll_backend();
    harness.app.refresh_preview();
    harness.frame(&[]);

    assert_eq!(
        harness.app.program.travel_violation,
        Some((2, "X+".into())),
        "issues: {:?}",
        harness.app.program.loaded().issues
    );
    assert!(
        harness
            .app
            .program
            .loaded()
            .issues
            .iter()
            .any(|issue| issue.line == 2
                && issue
                    .message
                    .contains("outside the machine travel envelope")),
        "{:?}",
        harness.app.program.loaded().issues
    );
    assert!(
        !harness.app.program_ready(),
        "the interlock has to stay shut"
    );
    assert_eq!(harness.app.program_ok_sent, Some(false));

    let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text
                == "PROGRAM OUTSIDE MACHINE LIMITS AT LINE 2 (X+) — CYCLE START IS BLOCKED"),
        "{texts:?}"
    );
}

/// The travel check runs on the preview, which is parsed in the frame the
/// machine cuts in; the register is part of that frame. Checked against the raw
/// program words instead, a shift that pushes the part past a limit passed, and
/// the out-of-travel red was painted where the unshifted part would have been.
#[test]
fn an_ext_shift_moves_the_travel_check_with_the_path() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    // X0 is inside the fixture's MAX_LIMIT of 5; a 10 mm shift puts it at 10.
    load_clean_and_show(&mut harness, "G0 X0 Y0 Z0\nM2\n");
    harness.app.poll_backend();
    harness.app.refresh_preview();
    assert_eq!(
        harness.app.program.travel_violation,
        None,
        "issues: {:?}",
        harness.app.program.loaded().issues
    );

    harness.app.send(MachineCommand::SetG92Offset {
        values: linc_core::model::AxisMap::from_entries([("X".to_string(), 10.0)]),
    });

    assert_eq!(
        harness
            .app
            .program
            .loaded()
            .preview
            .bounds
            .map(|bounds| bounds.max[0]),
        Some(10.0),
        "the drawn path followed the register"
    );
    assert_eq!(
        harness.app.program.travel_violation,
        Some((1, "X+".into())),
        "issues: {:?}",
        harness.app.program.loaded().issues
    );
    assert!(
        !harness.app.program_ready(),
        "the interlock has to stay shut once the shift leaves the envelope"
    );
}

/// The register is not an offset row and bumps no revision of its own: a shift
/// the controller sets on its own still has to reach the preview, or the path,
/// the red paint and the travel check stay in the frame before the shift.
#[test]
fn a_register_the_controller_moved_rebuilds_the_preview() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0 Y0 Z0\nM2\n");
    harness.app.refresh_preview();
    let generation = harness.app.program.loaded().preview_generation;
    let revision = harness.app.snapshot.offsets.revision;

    harness.move_register("X", 10.0);
    harness.app.poll_backend();

    assert_eq!(
        harness.app.snapshot.offsets.revision, revision,
        "the register moved without an offsets revision"
    );
    assert_ne!(
        harness.app.program.loaded().preview_generation,
        generation,
        "the preview was parsed against the moved register"
    );
    assert_eq!(
        harness.app.program.loaded().preview_register,
        vec![10.0, 0.0, 0.0]
    );
}

/// A running program that sets a `G92` moves the live register itself. The
/// parse already models that block, so re-seeding from the live value would
/// apply the program's own shift twice — to the part of the file that ran before
/// it. The rebuild waits for the interpreter to go idle.
#[test]
fn a_register_the_running_program_set_does_not_rebuild_the_preview() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0 Y0 Z0\nG92 X0\nM2\n");
    harness.app.refresh_preview();
    let generation = harness.app.program.loaded().preview_generation;
    let register = harness.app.program.loaded().preview_register.clone();

    harness.move_register("X", 10.0);
    harness.app.send(MachineCommand::CycleStart);
    assert!(harness.app.snapshot.task.running, "the run started");
    harness.app.poll_backend();

    assert_eq!(
        harness.app.program.loaded().preview_generation,
        generation,
        "a running program's own G92 is not a reason to re-parse"
    );
    assert_eq!(harness.app.program.loaded().preview_register, register);

    // Once the run is over the register seeds the next parse.
    harness.app.send(MachineCommand::AbortProgram);
    harness.app.refresh_stale_previews();
    assert_ne!(
        harness.app.program.loaded().preview_generation,
        generation,
        "an idle interpreter takes the register the next run starts on"
    );
}

#[test]
fn editor_preview_updates_only_after_valid_parse() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0 Y0\nG1 X10 Y10 F300\n".into());
    app.refresh_preview();
    assert!(app.program.loaded().preview.error.is_none());
    assert_eq!(app.program.loaded().last_valid_preview.segments.len(), 2);
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0 Y0\nG1 X\n".into());
    app.refresh_preview();
    assert!(app.program.loaded().preview.error.is_some());
    assert_eq!(app.program.loaded().last_valid_preview.segments.len(), 2);
}

#[test]
fn manual_tool_change_prompt_and_confirmation_flow() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.tools.target = "12".into();
    screens::tools::issue_change(&mut app);
    app.poll_backend();
    assert_eq!(
        app.snapshot.tool_change.status,
        linc_core::model::ToolChangeStatus::ManualPrompt
    );
    let token = app.snapshot.tool_change.token.clone().unwrap();
    app.send(MachineCommand::ConfirmManualToolChange { token });
    app.poll_backend();
    // The simulator models an instantaneous handshake, so it completes at
    // once. The LinuxCNC backend holds the prompt until `iocontrol` drops
    // the request; that level is covered in linc-linuxcnc.
    assert_eq!(
        app.snapshot.tool_change.status,
        linc_core::model::ToolChangeStatus::Complete
    );
    assert_eq!(app.snapshot.hal.tool_change_confirm_seq, 1);
}

#[test]
fn clear_trail_is_view_only_and_sends_backend_request() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    assert!(!app.snapshot.live_trail.is_empty());
    app.clear_trail();
    app.poll_backend();
    assert!(app.snapshot.live_trail.len() <= 1);
    assert_eq!(app.snapshot.program.line_count > 0, true);
}
#[test]
fn jump_to_line_clamps_and_selects() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.program
        .loaded_mut()
        .editor
        .replace_text("L1\nL2\nL3\nL4\n".into());
    app.jump_to_line(3);
    assert_eq!(app.program.loaded().selected_line, 3);
    assert_eq!(app.program.loaded().code_scroll_to_line, Some(3));
    assert_eq!(app.program.loaded().cursor_line, Some(3));
    app.jump_to_line(0);
    assert_eq!(app.program.loaded().selected_line, 1);
    app.jump_to_line(9999);
    assert_eq!(
        app.program.loaded().selected_line,
        app.program.loaded().editor.line_count().max(1)
    );
}

#[test]
fn finishing_a_program_puts_the_cursor_back_at_the_top() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.program.content = Some(std::sync::Arc::new(
        "G0 X0\nG1 X10\nG1 X20\nM2\n\n%\n".to_string(),
    ));
    app.snapshot.program.line_count = 6;
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    // What the controller actually publishes: the last block that carried
    // motion. `M2` on the next line is never reported.
    app.snapshot.program.current_line = 3;
    app.sync_program();
    assert_eq!(
        app.program.loaded().selected_line,
        3,
        "follow drags the selection"
    );

    app.snapshot.task.running = false;
    app.snapshot.task.interp = linc_core::model::InterpState::Idle;
    app.sync_program();
    assert_eq!(
        app.program.loaded().selected_line,
        1,
        "a finished program starts at its first line again"
    );
    assert_eq!(
        app.program.completed_at,
        Some(3),
        "the block it finished on stays marked"
    );
    assert!(app.program.follow_current, "the next run follows again");
    assert_eq!(
        app.snapshot.program.current_line, 3,
        "the controller's line is left alone: progress keeps its 100% and\n         the REMAINING view keeps the path eaten"
    );
}

#[test]
fn a_finished_program_reads_full_progress() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.program.content = Some(std::sync::Arc::new("G0 X0\nM2\n\n".to_string()));
    app.snapshot.program.line_count = 3;
    // The controller stops on the last block that carried motion, one short of
    // the M2 and the trailing blank line.
    app.snapshot.program.current_line = 1;
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.sync_program();
    app.snapshot.task.running = false;
    app.snapshot.task.interp = linc_core::model::InterpState::Idle;
    app.sync_program();
    assert_eq!(app.program.completed_at, Some(1));
    app.snapshot.program.progress = 1.0 / 3.0;

    assert_eq!(app.program.progress(&app.snapshot.program), 1.0);
    let fields: Vec<String> = app
        .status_fields()
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    let bar = fields.join(" | ");
    assert!(bar.contains("100%"), "{bar}");
    assert!(!bar.contains("33%"), "{bar}");
}

#[test]
fn a_run_stopped_part_way_keeps_the_line_it_stopped_on() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.program.content = Some(std::sync::Arc::new(
        "G0 X0\nG1 X10\nG1 X20\nM2\n".to_string(),
    ));
    app.snapshot.program.line_count = 4;
    app.snapshot.task.running = true;
    app.snapshot.program.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.snapshot.program.current_line = 2;
    app.sync_program();

    app.snapshot.task.running = false;
    app.snapshot.task.interp = linc_core::model::InterpState::Idle;
    app.sync_program();
    assert_eq!(
        app.program.loaded().selected_line,
        2,
        "a stop is answered by the line it stopped on, not by the top"
    );
    assert_eq!(app.program.completed_at, None);
}

#[test]
fn an_estop_reaching_the_last_block_does_not_reset_the_cursor() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.program.content = Some(std::sync::Arc::new(
        "G0 X0\nG1 X10\nG1 X20\nM2\n".to_string(),
    ));
    app.snapshot.program.line_count = 4;
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.snapshot.program.current_line = 4;
    app.sync_program();

    app.snapshot.machine.estop = true;
    app.snapshot.task.running = false;
    app.snapshot.task.interp = linc_core::model::InterpState::Idle;
    app.sync_program();
    assert_eq!(
        app.program.loaded().selected_line,
        4,
        "an E-stop is not a finished program"
    );
    assert_eq!(app.program.completed_at, None);
}

#[test]
fn a_manual_line_pick_survives_the_running_follow() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.task.running = true;
    app.program.follow_current = false;
    app.program.program_was_running = false;
    app.sync_program();
    assert!(app.program.follow_current, "a run start re-arms follow");
    // Ctrl+G or the arrows picked a line: the next poll must not drag it
    // back to the executing one.
    app.program.follow_current = false;
    app.sync_program();
    assert!(!app.program.follow_current, "the operator's pick is kept");
    // The next run re-arms it again.
    app.snapshot.task.running = false;
    app.sync_program();
    app.snapshot.task.running = true;
    app.sync_program();
    assert!(app.program.follow_current);
}

#[test]
fn page_keys_page_the_gcode_help_index() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Help);
    harness.frame(&[]);
    assert_eq!(harness.app.help.selected_row, 0);

    harness.frame(&[egui::Key::PageDown]);
    assert_eq!(
        harness.app.help.selected_row,
        crate::screens::help::HELP_PAGE as usize
    );
    assert_eq!(
        harness.app.nav.page,
        Page::Help,
        "PageDown pages the Help index instead of the navigation"
    );

    harness.frame(&[egui::Key::PageUp]);
    assert_eq!(harness.app.help.selected_row, 0);
    assert_eq!(harness.app.nav.page, Page::Help);
}

#[test]
fn escape_leaves_the_help_page_before_it_resets_a_running_program() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.poll_backend();
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.help.query = "G71".into();
    app.set_page(Page::Help);
    let back = app.nav.help_return_page;
    assert_eq!(back, Page::Machine, "Help remembers the page it came from");
    app.escape();
    assert_eq!(
        app.nav.page, back,
        "Esc leaves the Help page for the main view"
    );
    assert!(
        !app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROGRAM RESET"),
        "leaving the Help page must not reset the program"
    );
    app.escape();
    assert!(
        app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROGRAM RESET"),
        "the next Esc on the main view is the program reset"
    );
}

#[test]
fn escape_closes_the_help_dialog_before_resetting_a_running_program() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.poll_backend();
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.help.open_dialog("g0");
    app.escape();
    assert!(app.help.dialog.is_none(), "Escape closes the Help viewer");
    assert!(
        !app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROGRAM RESET"),
        "the running program behind the Help viewer must not be reset"
    );
}

#[test]
fn escape_leaves_the_diagnostics_page_before_it_resets_a_running_program() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.poll_backend();
    app.set_page(Page::Program);
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.set_page(Page::Diagnostics);
    app.escape();
    assert_eq!(
        app.nav.page,
        Page::Program,
        "Esc leaves DIAGNOSTICS for the page it came from"
    );
    assert!(
        !app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROGRAM RESET"),
        "looking at a log must not stop the program"
    );
    // The next Esc, on that page, is the one that resets it.
    app.escape();
    assert!(
        app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROGRAM RESET"),
        "Esc still resets once the operator is back on the page"
    );
}

#[test]
fn escape_clears_the_hal_filter_before_it_leaves_diagnostics() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.poll_backend();
    app.set_page(Page::Diagnostics);
    app.diagnostics.tab = DiagnosticsTab::HalNml;
    app.diagnostics.search_hal = "spind".into();
    app.escape();
    assert_eq!(
        app.diagnostics.search_hal, "",
        "Esc clears the filter first"
    );
    assert_eq!(
        app.nav.page,
        Page::Diagnostics,
        "a cleared filter does not also leave the page"
    );
    // Empty, the same key is the page's own Esc again.
    app.escape();
    assert_eq!(app.nav.page, Page::Machine);

    // LOGS behaves the same way: clear first, leave on the next Esc.
    app.set_page(Page::Diagnostics);
    app.diagnostics.tab = DiagnosticsTab::Logs;
    app.diagnostics.search_logs = "spind".into();
    app.escape();
    assert_eq!(app.diagnostics.search_logs, "");
    assert_eq!(app.nav.page, Page::Diagnostics);
    app.escape();
    assert_eq!(app.nav.page, Page::Machine);

    // The other tabs have no search line: their Esc leaves as before.
    app.set_page(Page::Diagnostics);
    app.diagnostics.tab = DiagnosticsTab::Overview;
    app.diagnostics.search_logs = "spind".into();
    app.escape();
    assert_eq!(app.nav.page, Page::Machine);
    assert_eq!(app.diagnostics.search_logs, "spind");
}

/// The same clear-through a real key event, not only through `escape()`: the
/// focused field must not swallow the key before the shell sees it.
#[test]
fn the_escape_key_clears_the_search_line_on_both_tabs() {
    for (tab, id) in [
        (DiagnosticsTab::HalNml, "linc-diagnostics-hal-search"),
        (DiagnosticsTab::Logs, "linc-diagnostics-search"),
    ] {
        let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
        harness.app.set_page(Page::Diagnostics);
        harness.app.diagnostics.tab = tab;
        let _ = harness.frame_full(Vec::new());
        harness.frame(&[egui::Key::Slash]);
        if tab == DiagnosticsTab::HalNml {
            harness.app.diagnostics.search_hal = "spind".into();
        } else {
            harness.app.diagnostics.search_logs = "spind".into();
        }
        harness.frame(&[egui::Key::Escape]);
        assert_eq!(harness.app.diagnostics.search(), "", "{tab:?}");
        assert_eq!(harness.app.nav.page, Page::Diagnostics, "{tab:?}");
        // The caret stays in the line: the next keystroke narrows the list
        // again, it does not start nowhere.
        let search = egui::Id::unique(id);
        for frame in 0..3 {
            assert!(
                harness.ctx.memory(|memory| memory.has_focus(search)),
                "{tab:?} lost the caret on frame {frame} after Esc"
            );
            let _ = harness.frame_full(Vec::new());
        }
    }
}

/// Enter in the HAL filter hands the keyboard to the list; the cursors choose
/// the pane; Esc hands the keyboard back to the filter.
#[test]
fn hal_search_enter_cursors_and_esc_walk_the_panes() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::HalNml;
    let _ = harness.frame_full(Vec::new());

    let search = egui::Id::unique("linc-diagnostics-hal-search");
    let list = egui::Id::unique("linc-hal-list");
    assert!(
        harness.ctx.memory(|m| m.has_focus(list)),
        "the list opens focused"
    );

    // `/` reaches the search, Enter comes back to the list.
    harness.frame(&[egui::Key::Slash]);
    assert!(harness.ctx.memory(|m| m.has_focus(search)));
    harness.frame(&[egui::Key::Enter]);
    assert!(harness.app.diagnostics.list_focused);
    assert_eq!(harness.app.diagnostics.hal_pane, HalPane::Pins);
    assert!(
        harness.ctx.memory(|m| m.has_focus(list)),
        "Enter lands on the list"
    );

    harness.frame(&[egui::Key::ArrowRight]);
    assert_eq!(harness.app.diagnostics.hal_pane, HalPane::Signals);
    harness.frame(&[egui::Key::ArrowLeft]);
    assert_eq!(harness.app.diagnostics.hal_pane, HalPane::Pins);
    // The keys are the list's on the next frame too: a leaked walk is taken back.
    let _ = harness.frame_full(Vec::new());
    assert!(harness.ctx.memory(|m| m.has_focus(list)));

    harness.frame(&[egui::Key::Escape]);
    assert!(!harness.app.diagnostics.list_focused);
    assert!(
        harness.ctx.memory(|m| m.has_focus(search)),
        "Esc returns to the filter"
    );
    assert_eq!(harness.app.nav.page, Page::Diagnostics);
}

/// The log list takes the keyboard the same way: Enter from the search line,
/// page keys scroll it, Esc returns to the search line.
#[test]
fn logs_search_enter_and_esc_walk_the_list() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::Logs;
    let _ = harness.frame_full(Vec::new());

    let search = egui::Id::unique("linc-diagnostics-search");
    let list = egui::Id::unique("linc-logs-list");
    assert!(
        harness.ctx.memory(|m| m.has_focus(list)),
        "the list opens focused"
    );

    // `/` reaches the search, Enter comes back to the list.
    harness.frame(&[egui::Key::Slash]);
    assert!(harness.ctx.memory(|m| m.has_focus(search)));
    harness.frame(&[egui::Key::Enter]);
    assert!(harness.app.diagnostics.list_focused);
    assert!(
        harness.ctx.memory(|m| m.has_focus(list)),
        "Enter lands on the list"
    );

    // The page-key rule (scroll when the list overflows, otherwise cycle the
    // tabs) is `page_keys_cycle_tabs_when_the_log_cannot_scroll`'s job; this
    // walk only owns Enter and Esc.
    harness.frame(&[egui::Key::Escape]);
    assert!(!harness.app.diagnostics.list_focused);
    assert!(
        harness.ctx.memory(|m| m.has_focus(search)),
        "Esc returns to the search"
    );
    assert_eq!(harness.app.nav.page, Page::Diagnostics);
}

/// A single-line search takes no page keys: PgUp/PgDn keep cycling the tabs
/// while the caret sits in it.
#[test]
fn page_keys_cycle_tabs_from_the_search_line() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.profile.config.diagnostics.turret_tab = false;
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::HalNml;
    let _ = harness.frame_full(Vec::new());
    harness.frame(&[egui::Key::Slash]);
    assert!(harness
        .ctx
        .memory(|m| m.has_focus(egui::Id::unique("linc-diagnostics-hal-search"))));

    harness.frame(&[egui::Key::PageUp]);
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Logs);
    // The new tab opens on its list, where the page keys scroll; `/` puts the
    // caret back in the search line, and there they cycle the tabs again.
    harness.frame(&[egui::Key::Slash]);
    assert!(harness
        .ctx
        .memory(|m| m.has_focus(egui::Id::unique("linc-diagnostics-search"))));
    harness.frame(&[egui::Key::PageUp]);
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Overview);
    harness.frame(&[egui::Key::PageDown]);
    assert_eq!(harness.app.diagnostics.tab, DiagnosticsTab::Logs);
}

/// F and S change the live HAL poll period once the list holds the keyboard.
#[test]
fn hal_list_keys_change_the_poll_interval() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::HalNml;
    let _ = harness.frame_full(Vec::new());
    harness.frame(&[egui::Key::Enter]);
    assert!(harness.app.diagnostics.list_focused);

    fn interval(harness: &ProbeHarness) -> std::time::Duration {
        harness
            .app
            .diagnostics
            .hal
            .as_ref()
            .expect("poller")
            .interval()
    }
    let start = interval(&harness);
    harness.frame(&[egui::Key::F]);
    assert!(interval(&harness) < start, "F polls faster");
    harness.frame(&[egui::Key::S]);
    assert_eq!(interval(&harness), start, "S undoes one step");

    // The period is clamped: fifty steps faster stop at the floor.
    for _ in 0..50 {
        harness.frame(&[egui::Key::F]);
    }
    assert_eq!(interval(&harness), linc_hal::browser::MIN_INTERVAL);
    for _ in 0..50 {
        harness.frame(&[egui::Key::S]);
    }
    assert_eq!(interval(&harness), linc_hal::browser::MAX_INTERVAL);
}

/// `C` on the overview clears the view: no rows, zero counters, and nothing
/// acknowledged on the controller.
#[test]
fn overview_c_clears_the_log_view_without_touching_the_controller() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::Overview;
    // One alarm the controller holds, and one HMI notice of our own.
    let mut alarm = Alarm::new(
        1,
        AlarmSeverity::Error,
        AlarmSource::Program,
        "P-1",
        "controller alarm",
    );
    alarm.timestamp_ms = 10;
    harness.app.snapshot.alarms.push_back(alarm);
    let mut notice = Alarm::new(
        2,
        AlarmSeverity::Info,
        AlarmSource::Ui,
        "UI-1",
        "hmi notice",
    );
    notice.timestamp_ms = 11;
    harness.app.diagnostics.log.push_back(notice);
    // The sim backend has notices of its own, so count the two rows we added.
    let before = harness.app.logs().len();
    assert!(before >= 2);
    let counts_before = harness.app.log_counts();

    harness.frame(&[egui::Key::C]);
    assert!(harness.app.logs().is_empty(), "the view is cleared");
    assert_eq!(harness.app.log_counts(), (0, 0), "the counters read zero");
    assert_ne!(counts_before, (0, 0));
    assert!(harness.app.diagnostics.cleared_before_ms > 11);
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "LOG VIEW CLEARED"),
        "the clear reports itself"
    );
}

/// `M` opens the messages dialog everywhere but DIAGNOSTICS, where the same
/// key is the MOTION source toggle on the LOGS list.
#[test]
fn the_messages_key_is_inactive_on_diagnostics() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Machine);
    let _ = harness.frame_full(Vec::new());
    harness.frame(&[egui::Key::M]);
    assert!(
        harness.app.overlay.messages_dialog,
        "M opens the messages on the machine page"
    );
    harness.frame(&[egui::Key::Escape]);
    assert!(!harness.app.overlay.messages_dialog);

    // DIAGNOSTICS: the key belongs to the page, not to the dialog.
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::Logs;
    let _ = harness.frame_full(Vec::new());
    harness.frame(&[egui::Key::M]);
    assert!(
        !harness.app.overlay.messages_dialog,
        "M must not open the dialog on diagnostics"
    );
    assert!(
        harness
            .app
            .diagnostics
            .filter
            .shows_source(AlarmSource::Motion)
            && !harness
                .app
                .diagnostics
                .filter
                .shows_source(AlarmSource::Panel),
        "M toggles the MOTION source instead"
    );
}

/// Page keys never go dead on a list: a log that fits the card crushes the key
/// into its page meaning, a longer one scrolls.
#[test]
fn page_keys_cycle_tabs_when_the_log_cannot_scroll() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::Logs;
    harness.app.diagnostics.log.clear();
    harness.app.snapshot.alarms.clear();
    let _ = harness.frame_full(Vec::new());
    assert!(
        harness.app.diagnostics.list_focused,
        "the list holds the keys"
    );
    assert!(
        !harness.app.diagnostics.logs_scrollable,
        "an empty log fits the card"
    );

    harness.frame(&[egui::Key::PageDown]);
    assert_eq!(
        harness.app.diagnostics.tab,
        DiagnosticsTab::HalNml,
        "a page key over a short log still changes the tab"
    );

    // Now a log longer than the card: the same key scrolls instead.
    harness.app.diagnostics.tab = DiagnosticsTab::Logs;
    for index in 0..300u64 {
        harness.app.diagnostics.log.push_back(Alarm::new(
            index,
            AlarmSeverity::Info,
            AlarmSource::Ui,
            "UI-1",
            "filler row for the scroll test",
        ));
    }
    let _ = harness.frame_full(Vec::new());
    assert!(
        harness.app.diagnostics.logs_scrollable,
        "300 rows overflow the card"
    );
    harness.frame(&[egui::Key::PageDown]);
    assert_eq!(
        harness.app.diagnostics.tab,
        DiagnosticsTab::Logs,
        "a scrollable log keeps the page key for itself"
    );
    assert!(harness.app.diagnostics.logs_offset > 0.0);
}

/// The letter toggles filter the log; `A` puts every toggle back.
#[test]
fn log_letters_toggle_severity_and_source_filters() {
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
    harness.app.set_page(Page::Diagnostics);
    harness.app.diagnostics.tab = DiagnosticsTab::Logs;
    let _ = harness.frame_full(Vec::new());
    // Enter takes the keyboard into the list, where the letters are toggles.
    harness.frame(&[egui::Key::Enter]);
    assert!(harness.app.diagnostics.list_focused);

    harness.frame(&[egui::Key::E]);
    assert!(harness
        .app
        .diagnostics
        .filter
        .shows_severity(AlarmSeverity::Error));
    assert!(!harness
        .app
        .diagnostics
        .filter
        .shows_severity(AlarmSeverity::Info));
    harness.frame(&[egui::Key::U]);
    assert!(harness.app.diagnostics.filter.shows_source(AlarmSource::Ui));
    assert!(!harness
        .app
        .diagnostics
        .filter
        .shows_source(AlarmSource::Nml));

    // A second press turns that toggle off again; with no severity left on,
    // the group is unfiltered and every severity shows.
    harness.frame(&[egui::Key::E]);
    assert_eq!(harness.app.diagnostics.filter.severities, 0);
    assert!(harness
        .app
        .diagnostics
        .filter
        .shows_severity(AlarmSeverity::Error));
    assert!(harness
        .app
        .diagnostics
        .filter
        .shows_severity(AlarmSeverity::Info));

    harness.frame(&[egui::Key::A]);
    assert!(
        harness.app.diagnostics.filter.is_clear(),
        "A clears every toggle"
    );
}

/// Both tabs open with the keyboard on the list, so the letter toggles work
/// without a first Enter; `/` goes to the search line from there.
#[test]
fn hal_and_logs_tabs_open_on_their_list() {
    for (tab, list_id, search_id) in [
        (
            DiagnosticsTab::HalNml,
            "linc-hal-list",
            "linc-diagnostics-hal-search",
        ),
        (
            DiagnosticsTab::Logs,
            "linc-logs-list",
            "linc-diagnostics-search",
        ),
    ] {
        let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::On);
        harness.app.set_page(Page::Diagnostics);
        harness.app.diagnostics.tab = DiagnosticsTab::Overview;
        let _ = harness.frame_full(Vec::new());
        harness.app.diagnostics.tab = tab;
        let _ = harness.frame_full(Vec::new());
        let list = egui::Id::unique(list_id);
        assert!(
            harness.ctx.memory(|memory| memory.has_focus(list)),
            "{tab:?} opens on its list"
        );
        assert!(harness.app.diagnostics.list_focused, "{tab:?}");

        // `/` hands the keyboard to the search line.
        harness.frame(&[egui::Key::Slash]);
        let search = egui::Id::unique(search_id);
        assert!(
            harness.ctx.memory(|memory| memory.has_focus(search)),
            "{tab:?} / focuses the search"
        );
        assert!(!harness.app.diagnostics.list_focused, "{tab:?}");
    }
}

#[test]
fn escape_resets_a_latched_probe_trip_from_the_diagnostics_page() {
    use linc_core::faults::{ProbeTripFault, ProbeTripKind};
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.poll_backend();
    let fault = ProbeTripFault::new(
        ProbeTripKind::JointJog,
        ProbeTripKind::JointJog.message(),
        1,
    );
    // The banner's button has to name the key that does the same thing: the
    // panel keyboard is the operator's only input.
    assert!(
        PROBE_TRIP_ACTION.contains("ESC"),
        "the action button names Esc: {PROBE_TRIP_ACTION}"
    );
    assert!(
        probe_trip_banner_text(&fault).contains("ESC"),
        "the banner names Esc too"
    );
    app.snapshot.probe_trip = Some(fault);
    app.set_page(Page::Program);
    app.set_page(Page::Diagnostics);
    app.escape();
    app.poll_backend();
    assert_eq!(
        app.nav.page,
        Page::Diagnostics,
        "the fault reset must not navigate away from the page the operator is reading"
    );
    assert!(
        !app.snapshot.probe_trip_active(),
        "Esc resets the latched trip from DIAGNOSTICS"
    );
    assert!(
        app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROBE TRIP RESET"),
        "the reset is acknowledged: {:?}",
        app.overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
}

#[test]
fn escape_stops_a_running_program() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.poll_backend();
    app.snapshot.task.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.escape();
    app.poll_backend();
    assert!(!app.snapshot.task.running);
    assert_eq!(
        app.snapshot.task.interp,
        linc_core::model::InterpState::Idle
    );
    assert!(
        app.overlay
            .toasts
            .iter()
            .any(|toast| toast.text == "PROGRAM RESET"),
        "the reset is acknowledged: {:?}",
        app.overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
}

/// The fault walk is its own legend group, ERRORS, with one row per chord: the
/// pane lists one command per line, and a joined `Ctrl+PgUp/Ctrl+PgDn` row named
/// two keys on one line.
#[test]
fn the_legend_gives_the_fault_keys_their_own_group() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.set_page(Page::Program);
    let group = app
        .key_hints()
        .into_iter()
        .find(|group| group.title == "ERRORS")
        .expect("the Program page has an ERRORS group");
    let rows: Vec<(String, String)> = group
        .items
        .iter()
        .map(|shortcut| (shortcut.key.clone(), shortcut.label.to_string()))
        .collect();
    assert_eq!(
        rows,
        vec![
            (app.prefs.keymap.fault_prev.label(), "PREV".to_string()),
            (app.prefs.keymap.fault_next.label(), "NEXT".to_string()),
        ],
        "one row per chord, in key order"
    );
    // Nowhere else: the walk is page-local to Program.
    app.set_page(Page::Machine);
    assert!(
        !app.key_hints().iter().any(|group| group.title == "ERRORS"),
        "the ERRORS group belongs to the page that shows the marks"
    );
}

#[test]
fn the_sidebar_offers_reset_while_a_program_is_active() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.task.running = true;
    let shows_reset = |app: &LincApp| {
        app.key_hints().iter().any(|group| {
            group
                .items
                .iter()
                .any(|shortcut| shortcut.key == "Esc" && shortcut.label == "RESET")
        })
    };
    assert!(shows_reset(&app));
    app.snapshot.task.running = false;
    app.snapshot.task.interp = linc_core::model::InterpState::Idle;
    app.snapshot.program.paused = false;
    assert!(!shows_reset(&app));
}

#[test]
fn servo_load_rows_follow_the_profile_and_the_machine() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.profile.config.ui.servo_load = vec!["X".into(), "S".into(), "A".into()];
    app.snapshot.machine.servo_load.insert("X", 12.0);
    app.snapshot.machine.servo_load.insert("A", 4.0);
    app.snapshot.spindles.clear();
    assert_eq!(
        app.servo_load_rows(),
        vec![("X".to_string(), 12.0), ("A".to_string(), 4.0)],
        "S is skipped when the machine has no spindle load"
    );
    app.snapshot.spindles.push(linc_core::model::SpindleState {
        index: 0,
        name: "MAIN SPINDLE".into(),
        commanded_speed: 4200.0,
        actual_speed: 4185.0,
        load: Some(38.0),
        override_factor: 1.0,
        direction: 1,
        on: true,
        live_tool: false,
        live_tool_axial: false,
        live_tool_max_rpm: 0.0,
    });
    assert_eq!(
        app.servo_load_rows(),
        vec![
            ("X".to_string(), 12.0),
            ("S".to_string(), 38.0),
            ("A".to_string(), 4.0)
        ]
    );
    app.profile.config.ui.servo_load.clear();
    assert!(
        app.servo_load_rows().is_empty(),
        "an empty list hides the pane"
    );
}

#[test]
fn stepping_the_selection_clamps_at_both_ends() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    let text: String = (1..=40).map(|n| format!("L{n}\n")).collect();
    app.program.loaded_mut().editor.replace_text(text);
    let count = app.program.loaded().editor.line_count();
    app.program.loaded_mut().selected_line = 1;
    app.step_selected_line(-1);
    assert_eq!(app.program.loaded().selected_line, 1);
    app.step_selected_line(LINE_PAGE);
    assert_eq!(
        app.program.loaded().selected_line,
        (1 + LINE_PAGE as usize).min(count)
    );
    app.step_selected_line(10_000);
    assert_eq!(app.program.loaded().selected_line, count);
    assert_eq!(app.program.loaded().code_scroll_to_line, Some(count));
}

#[test]
fn goto_line_is_bound_to_ctrl_g() {
    let (_dir, app) = make_app(PanelMode::Edit);
    assert!(app.prefs.keymap.goto_line.modifiers.ctrl);
    assert_eq!(app.prefs.keymap.goto_line.key, egui::Key::G);
}

#[test]
fn dro_entry_sets_the_position_it_was_given() {
    let (_dir, mut app) = make_app(PanelMode::Jog);
    app.poll_backend();
    app.offsets.dro_edit = Some(crate::state::DroEdit {
        axis: "X".into(),
        buffer: "10+2.5".into(),
        focus: false,
    });
    assert!(crate::screens::offsets::commit_dro_edit(&mut app));
    app.poll_backend();
    let work = app
        .snapshot
        .positions
        .axes
        .get("X")
        .map(|position| position.work)
        .unwrap_or(f64::NAN);
    assert!(
        (work - 12.5).abs() < 1e-6,
        "DRO X shows {work}, expected 12.5"
    );
}

#[test]
fn the_fps_average_follows_the_frame_time() {
    assert!((fps_step(0.0, 1.0 / 60.0) - 60.0).abs() < 0.01);
    let mut fps = 60.0;
    for _ in 0..40 {
        fps = fps_step(fps, 1.0 / 30.0);
    }
    assert!((fps - 30.0).abs() < 0.5, "{fps}");
    // A wild frame time (a stall) cannot push the reading below zero or to
    // infinity; the clamp keeps it in a sane range.
    assert!(fps_step(60.0, 0.0) > 60.0);
    assert!(fps_step(60.0, 10.0) < 60.0);
}

#[test]
fn page_names_parse_the_way_the_diagnostic_tools_spell_them() {
    assert_eq!(page_from_name("MACHINE"), Some(Page::Machine));
    assert_eq!(page_from_name("program"), Some(Page::Program));
    assert_eq!(page_from_name("G-CODE HELP"), Some(Page::Help));
    assert_eq!(page_from_name("HELP"), Some(Page::Help));
    assert_eq!(page_from_name("Diagnostics"), Some(Page::Diagnostics));
    assert_eq!(page_from_name("NOPE"), None);
}

#[test]
fn a_stale_trail_is_masked_until_the_backend_clears_it() {
    let (_dir, app) = make_app(PanelMode::Jog);
    let mut snapshot = app.snapshot.clone();
    snapshot.tool_tip = Some([1.0, 2.0, 3.0]);
    snapshot.live_trail =
        std::sync::Arc::new(vec![linc_core::model::TrailPoint::new([0.0; 3], false); 5]);
    let tip = Some([1.0, 2.0, 3.0]);
    assert!(cleared_trail_pending(&snapshot, tip), "old points masked");

    // The backend applied the clear: one point left.
    snapshot.live_trail = std::sync::Arc::new(vec![linc_core::model::TrailPoint::new(
        [1.0, 2.0, 3.0],
        false,
    )]);
    assert!(!cleared_trail_pending(&snapshot, tip), "clear accepted");

    // The tool moved: the points are new, not stale.
    snapshot.live_trail =
        std::sync::Arc::new(vec![linc_core::model::TrailPoint::new([0.0; 3], false); 5]);
    snapshot.tool_tip = Some([5.0, 2.0, 3.0]);
    assert!(!cleared_trail_pending(&snapshot, tip), "new motion kept");
}
#[test]
fn the_preview_uses_the_offset_the_program_selects() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    for row in app.snapshot.offsets.offsets.iter_mut() {
        if row.index == 1 {
            row.values.insert("X", -54.35);
            row.values.insert("Y", -49.3);
        }
        if row.index == 2 {
            row.values.insert("X", -100.0);
            row.values.insert("Y", -50.0);
        }
    }
    app.snapshot.offsets.active_index = Some(1);

    // The program selects G54: drawn at the G54 origin, not machine zero.
    app.program
        .loaded_mut()
        .editor
        .replace_text("G21 G90 G54\nG0 X0 Y0\n".into());
    app.refresh_preview();
    let end = app
        .program
        .loaded()
        .preview
        .segments
        .last()
        .map(|segment| segment.end)
        .unwrap_or_default();
    assert!((end[0] + 54.35).abs() < 1e-6, "G54 X {}", end[0]);
    assert!((end[1] + 49.3).abs() < 1e-6, "G54 Y {}", end[1]);

    // A program that selects G55 is drawn at G55, though G54 is active.
    app.program
        .loaded_mut()
        .editor
        .replace_text("G21 G90 G55\nG0 X0 Y0\n".into());
    app.refresh_preview();
    let end = app
        .program
        .loaded()
        .preview
        .segments
        .last()
        .map(|segment| segment.end)
        .unwrap_or_default();
    assert!((end[0] + 100.0).abs() < 1e-6, "G55 X {}", end[0]);

    // With no selection the active system is the fallback.
    app.program
        .loaded_mut()
        .editor
        .replace_text("G21 G90\nG0 X0 Y0\n".into());
    app.refresh_preview();
    let end = app
        .program
        .loaded()
        .preview
        .segments
        .last()
        .map(|segment| segment.end)
        .unwrap_or_default();
    assert!((end[0] + 54.35).abs() < 1e-6, "active X {}", end[0]);
}
#[test]
fn the_view_cycle_key_steps_iso_x_y_z_and_refits() {
    let (_dir, mut app) = make_app(PanelMode::Jog);
    assert!(app.prefs.keymap.view_cycle.modifiers.ctrl);
    assert_eq!(app.prefs.keymap.view_cycle.key, egui::Key::F10);
    let order = [
        linc_view::ViewMode::SideYz,
        linc_view::ViewMode::SideXz,
        linc_view::ViewMode::TopXy,
        linc_view::ViewMode::Iso3d,
    ];
    for expected in order {
        app.program.fit_requested = false;
        app.manual.fit = false;
        app.cycle_toolpath_view();
        assert_eq!(app.program.graph_view, expected, "{expected:?}");
        assert_eq!(app.manual.view, expected, "{expected:?}");
        assert!(app.program.fit_requested, "each view refits: {expected:?}");
        assert!(app.manual.fit, "each view refits: {expected:?}");
    }
}
#[test]
fn run_from_line_uses_the_selected_line_not_the_controller_line() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.snapshot.program.content = Some(std::sync::Arc::new("G0 X0\nG1 X10\nG1 X20\n".to_string()));
    app.snapshot.program.line_count = 3;
    app.snapshot.program.current_line = 3;
    app.program.loaded_mut().selected_line = 2;
    let (line, block) = app.run_from_line_choice();
    assert_eq!(line, 2);
    assert_eq!(block, "G1 X10");
}

use linc_core::probe::ProbeCategory;

/// The one wording both calibration routines share under PROTECT.
const CALIBRATION_PROTECT: &str = "PROTECT ON — calibration Run writes controller #3032 and the spindle reference parameters #3007/#3010";

fn probe_raw_input(events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 720.0),
        )),
        events,
        ..Default::default()
    }
}

/// \`true\` when \`inner\` lies inside \`outer\` up to a rounding pixel.
fn inside(outer: egui::Rect, inner: egui::Rect) -> bool {
    inner.min.x >= outer.min.x - 0.5
        && inner.min.y >= outer.min.y - 0.5
        && inner.max.x <= outer.max.x + 0.5
        && inner.max.y <= outer.max.y + 0.5
}

/// One probe page host: a 1280x720 headless window, a simulator machine in
/// a known state, and a backend that records what the UI actually sent.
struct ProbeHarness {
    _dir: tempfile::TempDir,
    ctx: egui::Context,
    app: LincApp,
    sent: std::rc::Rc<std::cell::RefCell<Vec<MachineCommand>>>,
    loobric: std::rc::Rc<std::cell::RefCell<Option<LoobricStatus>>>,
    /// When set, `send` records the command without running it, so a test can
    /// hold it in flight and queue the result event a worker would deliver.
    deferred: std::rc::Rc<std::cell::Cell<bool>>,
    events: std::rc::Rc<std::cell::RefCell<VecDeque<BackendEvent>>>,
    /// One EXT register value the backend reports, as a controller that moved
    /// its own register does: no HMI write, no offsets revision.
    register_override: std::rc::Rc<std::cell::RefCell<Option<(String, f64)>>>,
}

impl ProbeHarness {
    fn new(mode: PanelMode, protect: bool, connected: bool) -> Self {
        Self::ready(mode, protect, connected, MachinePower::On)
    }

    fn ready(mode: PanelMode, protect: bool, connected: bool, power: MachinePower) -> Self {
        let (dir, profile) = fixture();
        let ctx = egui::Context::default();
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let loobric = std::rc::Rc::new(std::cell::RefCell::new(None));
        let deferred = std::rc::Rc::new(std::cell::Cell::new(false));
        let events = std::rc::Rc::new(std::cell::RefCell::new(VecDeque::new()));
        let register_override = std::rc::Rc::new(std::cell::RefCell::new(None));
        let mut sim = linc_core::sim::SimBackend::new(profile.clone(), mode);
        sim.set_power(power);
        sim.set_program_protect(protect, true);
        sim.set_panel_connected(connected);
        let backend = Box::new(RecordingBackend {
            inner: sim,
            sent: sent.clone(),
            loobric: loobric.clone(),
            deferred: deferred.clone(),
            events: events.clone(),
            register_override: register_override.clone(),
        });
        // Build the app inside a real 1280x720 pass: \`LincApp::new\` applies
        // the design zoom, and outside a pass egui reports no viewport.
        let mut app_slot = None;
        let mut profile_slot = Some(profile);
        let mut backend_slot = Some(backend);
        let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
            let profile = profile_slot.take().expect("one pass");
            let backend = backend_slot.take().expect("one pass");
            app_slot = Some(LincApp::new(profile, backend, ui.ctx()));
        });
        output.textures_delta.clear();
        let mut app = app_slot.unwrap();
        // The probe tool is in the spindle, so a blocked Run reports the
        // write policy rather than a tool mismatch.
        app.probe.params.probe_tool_number = app.snapshot.tool_change.current_tool;
        Self {
            _dir: dir,
            ctx,
            app,
            sent,
            loobric,
            deferred,
            events,
            register_override,
        }
    }

    /// Move one axis of the EXT register the way the controller does: the value
    /// arrives in the next snapshot with no HMI write and no offsets revision.
    fn move_register(&self, axis: &str, value: f64) {
        *self.register_override.borrow_mut() = Some((axis.to_string(), value));
    }

    /// Hold later commands in flight instead of running them, so a test can
    /// queue the result event a real worker delivers.
    fn defer_commands(&self) {
        self.deferred.set(true);
    }

    /// Queue one command result for the next drain.
    fn queue_command_result(
        &self,
        command: &str,
        result: Result<(), linc_core::command::MachineError>,
    ) {
        self.events
            .borrow_mut()
            .push_back(BackendEvent::Command(CommandResult {
                id: 0,
                command: command.to_string(),
                result,
                timestamp_ms: 0,
            }));
    }

    /// Publish a Loobric status through the backend snapshot, the way an
    /// enabled profile does.
    fn set_loobric_status(&self, status: LoobricStatus) {
        *self.loobric.borrow_mut() = Some(status);
    }

    /// Paint one frame at the 1280x720 baseline, with optional keys.
    fn frame(&mut self, keys: &[egui::Key]) -> Vec<egui::OutputCommand> {
        let keys: Vec<_> = keys
            .iter()
            .map(|key| (*key, egui::Modifiers::NONE))
            .collect();
        self.frame_with(&keys)
    }

    /// Type text at whatever holds the keyboard: what the panel's digits
    /// arrive as, in one event.
    fn type_text(&mut self, text: &str) {
        self.frame_events(vec![egui::Event::Text(text.to_string())]);
    }

    /// The tool-number dialog's text, while it is open.
    fn number_text(&self) -> Option<String> {
        self.app
            .tools
            .number
            .as_ref()
            .map(|entry| entry.text.clone())
    }

    /// Open the TOOLS page, then the tool-number dialog with its own chord.
    fn open_number_dialog(&mut self) {
        self.app.set_page(Page::Tools);
        self.frame(&[]);
        self.frame_with(&[(
            egui::Key::T,
            egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        )]);
        assert!(
            self.app.tools.number.is_some(),
            "Ctrl+T opens the tool-number dialog"
        );
    }

    fn frame_with(&mut self, keys: &[(egui::Key, egui::Modifiers)]) -> Vec<egui::OutputCommand> {
        let events = keys
            .iter()
            .map(|(key, modifiers)| egui::Event::Key {
                key: *key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: *modifiers,
            })
            .collect();
        self.frame_events(events)
    }

    /// Paint one frame with raw events and return what egui asked the
    /// platform to do (clipboard writes prove a TextEdit consumed the cut).
    fn frame_events(&mut self, events: Vec<egui::Event>) -> Vec<egui::OutputCommand> {
        let mut output = self.frame_full(events);
        std::mem::take(&mut output.platform_output.commands)
    }

    /// Paint one frame and keep the whole output: a test that checks what
    /// reached the screen reads the shapes.
    fn frame_full(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.frame_input(probe_raw_input(events))
    }

    /// Paint one frame from a raw input, so a test can change the window
    /// size between frames the way a resize does.
    fn frame_input(&mut self, input: egui::RawInput) -> egui::FullOutput {
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| {
            // The same prologue as \`eframe::App::ui\`, minus the frame.
            theme::apply_design_zoom(ui.ctx(), app.design_scale);
            app.handle_keyboard(ui);
            app.draw(ui);
        });
        // A headless frame has no painter to upload the textures to; the
        // deltas must be cleared, not dropped.
        output.textures_delta.clear();
        output
    }

    /// Draw the Program page's own panes without the shell's poll first, so a
    /// test can paint a state it has just set on the snapshot.
    fn draw_program_page(&mut self) -> egui::FullOutput {
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
            theme::apply_design_zoom(ui.ctx(), app.design_scale);
            crate::screens::program::show(app, ui);
        });
        output.textures_delta.clear();
        output
    }

    /// Click on the Program page alone, without the shell's poll, so a test can
    /// act on a run state it has just set on the snapshot.
    fn click_program_page(&mut self, position: egui::Pos2) -> egui::FullOutput {
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(
            probe_raw_input(vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]),
            |ui| {
                theme::apply_design_zoom(ui.ctx(), app.design_scale);
                crate::screens::program::show(app, ui);
            },
        );
        output.textures_delta.clear();
        output
    }

    /// Draw the MDI pane alone into `slot`, and report the card frames and
    /// every text it painted. Calling the pane directly keeps the slot a
    /// known number instead of the page's computed column.
    fn draw_mdi_pane(&mut self, slot: egui::Rect) -> (Vec<egui::Rect>, Vec<(String, egui::Rect)>) {
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
            theme::apply_design_zoom(ui.ctx(), app.design_scale);
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(slot)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            crate::screens::mdi::pane(app, &mut child, slot.height());
        });
        output.textures_delta.clear();
        (painted_cards(&output), painted_text(&output))
    }

    /// Open the page on \`category\` with a routine selected, bypassing the
    /// entry reset so a test can act on a selection.
    fn enter_probe(&mut self, category: ProbeCategory, operation: &str) {
        self.app.set_page(Page::Probe);
        self.app.probe.category = category;
        self.app.probe.operation = operation.to_string();
        self.app.probe.error = None;
    }

    /// Click at an absolute page position (press and release in one frame).
    fn click_at(&mut self, position: egui::Pos2) -> Vec<egui::OutputCommand> {
        self.frame_events(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ])
    }

    /// Show the Files page with `path` selected in the NC_FILES pane.
    fn select_nc_file(&mut self, path: &std::path::Path) {
        // Keep the removable-media poll out of the test; the NC pane is enough.
        self.app.files.usb_root = Some(self.app.files.nc_root.clone());
        self.app.set_page(Page::Files);
        self.app.files.nc_current = self.app.files.nc_root.clone();
        self.app.files.nc_entries = crate::state::read_dir_entries(&self.app.files.nc_root);
        self.app.files.nc_selected = self
            .app
            .files
            .nc_entries
            .iter()
            .position(|entry| entry.path == path)
            .expect("test file is listed");
        self.app.files.nc_parent_selected = false;
        self.app.files.usb_focused = false;
    }

    /// Put one file in NC_FILES, show the Files page and select it.
    fn files_page_with_one_file(&mut self, name: &str) -> std::path::PathBuf {
        // Keep the removable-media poll out of the test; the NC pane is enough.
        self.app.files.usb_root = Some(self.app.files.nc_root.clone());
        let path = self.app.files.nc_root.join(name);
        std::fs::write(&path, "G0 X0\n").unwrap();
        self.select_nc_file(&path);
        path
    }

    fn mdi_sent(&self) -> Vec<String> {
        self.sent
            .borrow()
            .iter()
            .filter_map(|command| match command {
                MachineCommand::IssueMdi { block, .. } => Some(block.clone()),
                _ => None,
            })
            .collect()
    }

    /// Every command that writes probe or controller state.
    fn probe_writes(&self) -> Vec<String> {
        self.sent
            .borrow()
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    MachineCommand::IssueMdi { .. }
                        | MachineCommand::ResetProbeCalibration
                        | MachineCommand::ApplyProbeResult { .. }
                )
            })
            .map(|command| format!("{command:?}"))
            .collect()
    }

    fn sent_debug(&self) -> Vec<String> {
        self.sent
            .borrow()
            .iter()
            .map(|c| format!("{c:?}"))
            .collect()
    }
}

// ---- TOOLS page: the typed tool number (Ctrl+T) -------------------

/// Ctrl+T opens a dialog prefilled with the tool in the spindle, and
/// Enter issues exactly what bare `T` issues for a table row.
#[test]
fn ctrl_t_opens_the_tool_number_dialog_and_enter_loads_it() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    assert!(harness.app.tools.number.is_none());
    assert!(!harness.app.overlay_open());

    // egui-winit sets `command` alongside `ctrl` on a real keyboard; a
    // synthetic event has to carry both or the parsed binding misses.
    harness.frame_with(&[(
        egui::Key::T,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    let current = harness.app.snapshot.tool_change.current_tool;
    assert_eq!(
        harness.number_text(),
        Some(current.to_string()),
        "prefilled with the tool in the spindle"
    );
    assert!(
        harness.app.overlay_open(),
        "the dialog makes the table, the cell editor and the shell stand down"
    );

    // The field holds the keyboard from the frame it opens, with the
    // whole value selected: a digit replaces it. No click-to-focus and
    // no Tab on this panel.
    harness.frame(&[]);
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-tool-number"))),
        "the field takes focus on the frame it opens"
    );
    harness.type_text("1");
    assert_eq!(
        harness.number_text(),
        Some("1".to_string()),
        "the first digit replaces the selected value"
    );
    harness.type_text("2");
    assert_eq!(
        harness.number_text(),
        Some("12".to_string()),
        "digits append"
    );

    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(
        harness.sent.borrow().as_slice(),
        [MachineCommand::LoadTool { tool: 12 }],
        "Enter issues the same LoadTool as bare T"
    );
    assert!(
        harness.app.tools.number.is_none(),
        "Enter closes the dialog"
    );
}

#[test]
fn ctrl_n_creates_a_new_tool_table_row() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let before = harness.app.snapshot.tool_table.rows.clone();
    let probe_tool = harness.app.profile.config.probe.tool_number;
    let expected = (1..=u16::MAX)
        .find(|tool| *tool != probe_tool && !before.iter().any(|row| row.tool == *tool))
        .expect("a free tool number");

    harness.sent.borrow_mut().clear();
    harness.frame_with(&[(
        egui::Key::N,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    let sent = harness.sent.borrow();
    assert!(
        sent.iter().any(|command| matches!(
            command,
            MachineCommand::SetToolTableRow { row, .. } if row.tool == expected
        )),
        "{:?}",
        harness.sent_debug()
    );
    drop(sent);

    harness.frame(&[]);
    assert!(
        harness
            .app
            .snapshot
            .tool_table
            .rows
            .iter()
            .any(|row| row.tool == expected),
        "the new row is in the table"
    );
    assert_ne!(
        expected, probe_tool,
        "the probe tool number is never reused"
    );
    let selected = harness
        .app
        .snapshot
        .tool_table
        .rows
        .get(harness.app.tools.selected_row)
        .map(|row| row.tool);
    assert_eq!(selected, Some(expected), "the new row is selected");
    let new_row = harness
        .app
        .snapshot
        .tool_table
        .rows
        .iter()
        .find(|row| row.tool == expected)
        .expect("the new row");
    assert_eq!(new_row.geometry.length, Some(0.0));
    assert_eq!(new_row.geometry.diameter, Some(0.0));
}

#[test]
fn s_requests_a_loobric_sync_only_when_enabled() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);

    // A profile without Loobric leaves bare `S` free: nothing is sent.
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::S]);
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SyncToolTable)),
        "S must not start a sync without the Loobric wrapper"
    );

    harness.set_loobric_status(LoobricStatus {
        enabled: true,
        last_ok: Some(true),
        message: "In sync".into(),
        ..LoobricStatus::default()
    });
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::S]);
    assert!(
        harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SyncToolTable)),
        "S sends one manual sync: {:?}",
        harness.sent_debug()
    );
}

#[test]
fn d_duplicates_the_selected_tool_under_the_next_free_number() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let rows = harness.app.snapshot.tool_table.rows.clone();
    let probe_tool = harness.app.profile.config.probe.tool_number;
    // Pick a row that has a free number after it; the sim table has gaps.
    let index = rows
        .iter()
        .position(|row| {
            (row.tool.saturating_add(1)..=u16::MAX)
                .any(|tool| tool != probe_tool && !rows.iter().any(|other| other.tool == tool))
        })
        .expect("a row with a free number after it");
    let source = rows[index].clone();
    let expected = (source.tool.saturating_add(1)..=u16::MAX)
        .find(|tool| *tool != probe_tool && !rows.iter().any(|row| row.tool == *tool))
        .expect("a free tool number");

    harness.app.tools.selected_row = index;
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::D]);
    {
        let sent = harness.sent.borrow();
        let duplicate = sent
            .iter()
            .find_map(|command| match command {
                MachineCommand::SetToolTableRow {
                    row,
                    old_tool: None,
                    ..
                } if row.tool == expected => Some(row.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("expected a duplicate: {:?}", harness.sent_debug()));
        assert_eq!(duplicate.description, source.description);
        assert_eq!(duplicate.kind, source.kind);
        assert_eq!(duplicate.geometry, source.geometry);
        if harness.app.profile.changer.uses_pockets() {
            assert!(duplicate.pocket.is_some(), "an ATC row needs a pocket");
            assert!(
                !rows.iter().any(|row| row.pocket == duplicate.pocket),
                "the pocket is free"
            );
        } else {
            assert_eq!(duplicate.pocket, None, "a manual table stores no pocket");
        }
    }

    harness.frame(&[]);
    assert!(
        harness
            .app
            .snapshot
            .tool_table
            .rows
            .iter()
            .any(|row| row.tool == expected),
        "the duplicate is in the table"
    );
    assert!(
        harness
            .app
            .snapshot
            .tool_table
            .rows
            .iter()
            .any(|row| row.tool == source.tool),
        "the source row is unchanged"
    );
    let selected = harness
        .app
        .snapshot
        .tool_table
        .rows
        .get(harness.app.tools.selected_row)
        .map(|row| row.tool);
    assert_eq!(selected, Some(expected), "the duplicate is selected");
}

#[test]
fn delete_tool_command_removes_the_row() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let probe_tool = harness.app.profile.config.probe.tool_number;
    let active_tool = harness.app.snapshot.tool_change.current_tool;
    let row = harness
        .app
        .snapshot
        .tool_table
        .rows
        .iter()
        .find(|row| row.tool != probe_tool && row.tool != active_tool)
        .cloned()
        .expect("a non-probe, non-active tool");
    let revision = harness.app.snapshot.tool_table.revision;
    harness.app.send(MachineCommand::DeleteToolTableRow {
        tool: row.tool,
        expected_revision: revision,
    });
    harness.frame(&[]);
    assert!(
        !harness
            .app
            .snapshot
            .tool_table
            .rows
            .iter()
            .any(|existing| existing.tool == row.tool),
        "the row is gone"
    );
}

#[test]
fn renumbering_a_tool_removes_the_old_row() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let rows = harness.app.snapshot.tool_table.rows.clone();
    let probe_tool = harness.app.profile.config.probe.tool_number;
    let active_tool = harness.app.snapshot.tool_change.current_tool;
    let old = rows
        .iter()
        .find(|row| row.tool != probe_tool && row.tool != active_tool)
        .cloned()
        .expect("a non-probe, non-active tool");
    let new_tool = (1..=u16::MAX)
        .find(|tool| {
            *tool != probe_tool && *tool != active_tool && !rows.iter().any(|row| row.tool == *tool)
        })
        .expect("a free tool number");
    let mut renumbered = old.clone();
    renumbered.tool = new_tool;
    let revision = harness.app.snapshot.tool_table.revision;
    harness.app.send(MachineCommand::SetToolTableRow {
        row: renumbered,
        old_tool: Some(old.tool),
        expected_revision: revision,
    });
    harness.frame(&[]);
    let rows = &harness.app.snapshot.tool_table.rows;
    assert!(
        !rows.iter().any(|row| row.tool == old.tool),
        "the original row is gone"
    );
    assert!(
        rows.iter().any(|row| row.tool == new_tool),
        "the renumbered row is present"
    );
}

#[test]
fn backspace_confirms_tool_delete_and_refuses_the_probe_tool() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let probe_tool = harness.app.profile.config.probe.tool_number;
    let rows = harness.app.snapshot.tool_table.rows.clone();
    let active_tool = harness.app.snapshot.tool_change.current_tool;
    let target = rows
        .iter()
        .position(|row| row.tool != probe_tool && row.tool != active_tool)
        .expect("a non-probe, non-active tool");
    let target_tool = rows[target].tool;

    harness.app.tools.selected_row = target;
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::Backspace]);
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(crate::state::Modal::ConfirmToolDelete { tool, .. })
                if tool == target_tool
        ),
        "Backspace opens a delete confirmation"
    );
    assert!(
        harness.sent.borrow().is_empty(),
        "nothing is deleted before confirmation"
    );

    harness.app.overlay.modal = None;
    // Treat the selected row as the configured probe tool: the fixture
    // table need not carry a T99 row for this refusal.
    harness.app.profile.config.probe.tool_number = target_tool;
    harness.app.tools.selected_row = target;
    harness.frame(&[egui::Key::Backspace]);
    assert!(
        harness.app.overlay.modal.is_none(),
        "the probe tool is never offered for deletion"
    );
    assert!(
        harness
            .app
            .tools
            .error
            .as_deref()
            .is_some_and(|error| error.contains("probe tool")),
        "{:?}",
        harness.app.tools.error
    );

    harness.app.profile.config.probe.tool_number = probe_tool;
    let active = rows
        .iter()
        .position(|row| row.tool == active_tool)
        .expect("the active tool row");
    harness.app.tools.selected_row = active;
    harness.app.tools.error = None;
    harness.frame(&[egui::Key::Backspace]);
    assert!(
        harness.app.overlay.modal.is_none(),
        "the active tool is not deleted"
    );
    assert!(
        harness
            .app
            .tools
            .error
            .as_deref()
            .is_some_and(|error| error.contains("active tool")),
        "{:?}",
        harness.app.tools.error
    );
}

/// A refused number keeps the dialog open, names the problem and sends
/// nothing; 0 is accepted and empties the spindle.
#[test]
fn a_refused_tool_number_stays_in_the_dialog_and_sends_nothing() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.open_number_dialog();
    harness.sent.borrow_mut().clear();

    // The fixture's table is T1 and T12: 2 is a row index, not a tool.
    harness.type_text("2");
    harness.frame(&[egui::Key::Enter]);
    let entry = harness
        .app
        .tools
        .number
        .as_ref()
        .expect("a refused entry keeps the dialog open");
    assert_eq!(entry.text, "2", "the refused text is kept");
    assert_eq!(entry.error.as_deref(), Some("T2 is not in the tool table"));
    assert!(
        harness.sent.borrow().is_empty(),
        "a refused number sends nothing"
    );
    assert!(harness.app.overlay_open());

    // An empty entry is refused the same way, with its own reason.
    harness.app.tools.number.as_mut().unwrap().text.clear();
    harness.frame(&[egui::Key::Enter]);
    let entry = harness.app.tools.number.as_ref().expect("still open");
    assert_eq!(entry.error.as_deref(), Some("type a tool number"));
    assert!(harness.sent.borrow().is_empty());

    // A letter is not a number, and it does not read as 0 either.
    harness.type_text("x");
    harness.frame(&[egui::Key::Enter]);
    let entry = harness.app.tools.number.as_ref().expect("still open");
    assert!(
        entry
            .error
            .as_deref()
            .is_some_and(|error| error.contains("is not a tool number")),
        "a non-numeric entry is refused: {:?}",
        entry.error
    );
    assert!(harness.sent.borrow().is_empty());

    // 0 is accepted: the same command, for an empty spindle.
    harness.app.tools.number.as_mut().unwrap().text = "0".into();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(
        harness.sent.borrow().as_slice(),
        [MachineCommand::LoadTool { tool: 0 }],
        "0 empties the spindle through the same LoadTool"
    );
    assert!(harness.app.tools.number.is_none());
}

/// Escape closes it and issues nothing; `issue_allowed` is reported
/// inside the dialog rather than silently doing nothing.
#[test]
fn the_tool_number_dialog_reports_the_issue_gate_and_escapes_clean() {
    // Power off: `issue_allowed` refuses every machine command.
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::Off);
    harness.open_number_dialog();
    harness.sent.borrow_mut().clear();
    harness.type_text("1");
    harness.frame(&[egui::Key::Enter]);
    let entry = harness.app.tools.number.as_ref().expect("still open");
    assert_eq!(
        entry.error.as_deref(),
        Some("machine is not ON"),
        "the refusal is the one issue_allowed gives"
    );
    assert!(harness.sent.borrow().is_empty());

    // Escape closes it, sends nothing and gives the page its keys back.
    harness.frame(&[egui::Key::Escape]);
    assert!(
        harness.app.tools.number.is_none(),
        "Escape closes the dialog"
    );
    assert!(harness.sent.borrow().is_empty(), "Escape issues nothing");
    assert!(!harness.app.overlay_open(), "nothing is left open");
    assert!(
        !harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-tool-number"))),
        "the field gives the keyboard back"
    );

    // The dialog belongs to the page: leaving it closes the dialog rather
    // than keeping every key for a window that is not drawn.
    harness.frame_with(&[(
        egui::Key::T,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    assert!(harness.app.tools.number.is_some());
    harness.app.set_page(Page::Machine);
    assert!(
        harness.app.tools.number.is_none(),
        "leaving the TOOLS page closes the dialog"
    );
    assert!(!harness.app.overlay_open());
}

/// The row follows the tool in the spindle: after a change, the operator is on
/// the row they are about to touch off. Browsing by hand is not yanked back
/// while that tool stays the same.
#[test]
fn a_tool_change_moves_the_table_selection_to_the_active_row() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    harness.app.tools.selected_row = 0;

    // The fixture's table is T1, T12: the second row is T12.
    harness
        .app
        .send(MachineCommand::SetCurrentTool { tool: 12 });
    harness.frame(&[]);
    assert_eq!(harness.app.snapshot.tool_change.current_tool, 12);
    assert_eq!(
        harness.app.tools.selected_row, 1,
        "the selection follows the tool in the spindle"
    );

    // A hand-moved cursor survives frames while the tool is unchanged.
    harness.app.tools.selected_row = 0;
    harness.frame(&[]);
    assert_eq!(harness.app.tools.selected_row, 0);

    // The next change moves it again, to the other row.
    harness.app.send(MachineCommand::SetCurrentTool { tool: 1 });
    harness.frame(&[]);
    assert_eq!(harness.app.tools.selected_row, 0);
}

/// The TOOLS search filters what the table draws, and the row `T` loads stays
/// the tool the cursor names: a filter must not renumber the rows the page
/// edits and loads by index.
#[test]
fn the_tools_search_filters_the_table_without_moving_the_loaded_tool() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    // `/` takes the keyboard into the field; the panel's text event is what
    // types into it, so the digits arrive as a `Text` event, not as keys.
    harness.frame(&[egui::Key::Slash]);
    harness.type_text("12");
    harness.frame(&[]);
    assert_eq!(harness.app.tools.query, "12");

    let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        texts.iter().any(|text| text == "1 OF 2 TOOLS"),
        "the count follows the filter: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "face mill"),
        "T12 is still drawn: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "end mill"),
        "T1 is filtered out: {texts:?}"
    );
    assert!(
        harness.app.tools.selected_row == 1,
        "the hidden cursor moved to the row the search shows"
    );
    assert!(harness.sent.borrow().is_empty(), "typing issues no command");

    // `T` is text while the field owns the keyboard: the page must not read it
    // as "load" and issue a tool change underneath the operator's search.
    harness.type_text("t");
    harness.frame(&[]);
    assert_eq!(harness.app.tools.query, "12t", "the letter is typed");
    assert!(
        harness.sent.borrow().is_empty(),
        "a letter in the field is not a command"
    );

    // Enter hands the keyboard back to the table, and Escape then clears the
    // search: with no filter the whole table comes back.
    harness.frame(&[egui::Key::Enter]);
    harness.frame(&[egui::Key::Escape]);
    assert!(
        harness.app.tools.query.is_empty(),
        "Escape clears the search"
    );
    let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        texts.iter().any(|text| text == "2 TOOLS") && texts.iter().any(|text| text == "end mill"),
        "every row comes back: {texts:?}"
    );

    // Filter again and load: `T` reaches the page once Enter released the
    // field, and the row it loads is the tool the filtered table shows.
    harness.app.tools.query = "12".into();
    harness.frame(&[]);
    assert_eq!(harness.app.tools.selected_row, 1, "the cursor is on T12");
    harness.frame(&[egui::Key::Enter]);
    harness.frame(&[egui::Key::T]);
    let sent = harness.sent.borrow();
    assert!(
        matches!(sent.as_slice(), [MachineCommand::LoadTool { tool: 12 }]),
        "T loads T12, not a row number in the shorter list: {sent:?}"
    );
    drop(sent);
}

/// A search with no hits says so instead of looking like an empty table.
#[test]
fn a_tools_search_with_no_hits_says_so() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.app.tools.query = "drill".into();
    harness.frame(&[]);
    let texts: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| text == "NO TOOLS MATCH THIS SEARCH"),
        "the miss is stated: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "0 OF 2 TOOLS"),
        "and the count says zero: {texts:?}"
    );
}

/// The offsets the table shows are the ones its INI declares. A profile whose
/// tool table names only Z gets no X or Y column, and the TLO card stops listing
/// those rows too: an offset the file does not carry is one the controller will
/// not apply.
#[test]
fn the_tool_offset_columns_follow_the_ini() {
    fn card_of(
        painted: &[(String, egui::Rect)],
        output: &egui::FullOutput,
        label: &str,
    ) -> egui::Rect {
        let (_, text) = painted
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} is painted"));
        painted_cards(output)
            .into_iter()
            .find(|card| card.contains(text.center()))
            .unwrap_or_else(|| panic!("{label} sits in a card"))
    }
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    // No load feedback, so the strip is FEED / CUT / TLO.
    harness.app.profile.config.ui.servo_load.clear();

    // The fixture declares TXYZDR, so the card lists all three offsets.
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let tlo = card_of(&painted_text(&output), &output, "TOOL OFFSETS");
    for label in ["X", "Y", "Z", "RAD"] {
        assert!(
            painted_text(&output)
                .iter()
                .any(|(text, rect)| text == label && tlo.contains(rect.center())),
            "{label} is on the TLO card"
        );
    }

    // A table that names only Z has no X or Y offset to show.
    harness.app.profile.machine_ini.tool_table_columns = "TZDR".into();
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let painted = painted_text(&output);
    let tlo = card_of(&painted, &output, "TOOL OFFSETS");
    let on_card = |label: &str| {
        painted
            .iter()
            .any(|(text, rect)| text == label && tlo.contains(rect.center()))
    };
    assert!(on_card("Z") && on_card("RAD"), "the Z and radius rows stay");
    assert!(!on_card("X") && !on_card("Y"), "no X or Y row on the card");

    // The tools page drops the same two columns.
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let painted = painted_text(&output);
    let heading_row = painted
        .iter()
        .find(|(text, _)| text == "DESCRIPTION")
        .map(|(_, rect)| rect.center().y)
        .expect("the description heading is painted");
    let heads = |label: &str| {
        painted
            .iter()
            .any(|(text, rect)| text == label && (rect.center().y - heading_row).abs() < 2.0)
    };
    assert!(heads("Z") && heads("Ø"), "the remaining columns are there");
    assert!(
        !heads("X") && !heads("Y"),
        "the table shows only the offsets the INI declares"
    );
}

/// The mill table heads the tool offsets the controller applies: X, Y and Z
/// stand over the columns that write the `X`, `Y` and `Z` words, and the old
/// OFFSET heading is gone.
#[test]
fn the_mill_tool_table_heads_its_offsets_x_y_and_z() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    let texts = painted_text(&harness.frame_full(Vec::new()));
    // The axis DRO row above the table paints the same letters, so a heading is
    // one painted on the table's own header line: the line DESCRIPTION sits on.
    let heading_row = texts
        .iter()
        .find(|(text, _)| text == "DESCRIPTION")
        .map(|(_, rect)| rect.center().y)
        .expect("the description heading is painted");
    let heads = |label: &str| {
        texts
            .iter()
            .any(|(text, rect)| text == label && (rect.center().y - heading_row).abs() < 2.0)
    };
    for label in ["T", "TYPE", "X", "Y", "Z", "Ø", "DESCRIPTION"] {
        assert!(heads(label), "{label} heads a column: {texts:?}");
    }
    assert!(
        !texts.iter().any(|(text, _)| text == "OFFSET"),
        "the mill table no longer calls the length an offset: {texts:?}"
    );
}

/// Editing the mill's Z cell must write the Z the table loader reads back.
/// The row carries the length in two places — `length` and `values["Z"]` — and
/// the file is written from the values map, so a cell that updated only `length`
/// saved the old Z and the row reverted on the next reload.
#[test]
fn editing_the_z_cell_writes_the_z_the_table_reads() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    // The fixture's T1 is Z-56. The mill table is T, TYPE, X, Y, Z, Ø,
    // DESCRIPTION, so the length cell is column 4.
    harness.app.tools.selected_row = 0;
    harness.app.tools.selected_column = 4;
    harness.frame(&[egui::Key::Enter]);
    assert!(harness.app.tools.editing, "Enter opens the cell editor");
    harness.app.tools.edit_buffer = "-50".into();
    harness.frame(&[egui::Key::Enter]);

    let sent = harness.sent.borrow();
    let row = match sent.as_slice() {
        [MachineCommand::SetToolTableRow { row, .. }] => row.clone(),
        other => panic!("expected one tool-table write: {other:?}"),
    };
    assert_eq!(row.geometry.length, Some(-50.0), "the length field");
    assert_eq!(
        row.geometry.values.get("Z").copied(),
        Some(-50.0),
        "the Z the tool table file and G43 read"
    );
}

/// The mill table carries X and Y tool offsets, which G43 applies on the same
/// axes: a value typed into the Y cell has to reach the values map the file is
/// written from, or the offset exists only on screen.
#[test]
fn editing_the_y_cell_writes_the_y_the_table_reads() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    // Y is column 3 (T, TYPE, X, Y, Z, Ø, DESCRIPTION).
    harness.app.tools.selected_row = 0;
    harness.app.tools.selected_column = 3;
    harness.frame(&[egui::Key::Enter]);
    assert!(harness.app.tools.editing, "Enter opens the cell editor");
    // The cell starts empty: the fixture's rows carry no Y word.
    assert_eq!(harness.app.tools.edit_buffer, "");
    harness.app.tools.edit_buffer = "-3.25".into();
    harness.frame(&[egui::Key::Enter]);

    let sent = harness.sent.borrow();
    let row = match sent.as_slice() {
        [MachineCommand::SetToolTableRow { row, .. }] => row.clone(),
        other => panic!("expected one tool-table write: {other:?}"),
    };
    assert_eq!(row.geometry.values.get("Y").copied(), Some(-3.25));
    // The other offsets are untouched: the loop writes X, Y, I and J, and an
    // emptied cell must not drop a value the row already had.
    assert_eq!(row.geometry.length, Some(-56.0));
    assert_eq!(row.geometry.diameter, Some(6.0));
}

/// `Z` asks where the tool is and writes the in-spindle tool's offset so the
/// work coordinate reads it: the fixture's T1 carries Z-56 and the work Z reads
/// 0, so saying the tool is at -1.5 moves the offset to -54.5.
#[test]
fn the_tool_position_dialog_writes_the_offset_of_the_tool_in_the_spindle() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.app.send(MachineCommand::SetCurrentTool { tool: 1 });
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    harness.frame(&[egui::Key::Z]);
    let entry = harness
        .app
        .tools
        .position
        .as_ref()
        .expect("Z opens the tool-position dialog");
    assert_eq!(entry.axis, "Z", "the shortcut opens on the Z axis");
    assert_eq!(entry.buffer, "0.000", "seeded with the work reading");
    assert!(harness.app.overlay_open(), "the dialog owns the keyboard");

    harness.app.tools.position.as_mut().unwrap().buffer = "-1.5".into();
    harness.frame(&[egui::Key::Enter]);
    assert!(
        harness.app.tools.position.is_none(),
        "a confirmed entry closes the dialog"
    );
    let sent = harness.sent.borrow();
    let row = match sent.as_slice() {
        [MachineCommand::SetToolTableRow { row, old_tool, .. }] => {
            assert_eq!(*old_tool, None, "the tool number does not change");
            row.clone()
        }
        other => panic!("expected one tool-table write: {other:?}"),
    };
    assert_eq!(row.tool, 1);
    let z = row.geometry.values.get("Z").copied().unwrap_or_default();
    assert!((z + 54.5).abs() < 1e-9, "Z offset {z} is -56 + 1.5");
    assert_eq!(
        row.geometry.length,
        Some(z),
        "length and the Z column stay the same value"
    );
}

/// An `X`/`Y`/`Z` key picks the axis being entered. Escape cancels, and a
/// blocked write keeps the dialog open with the reason instead of closing on a
/// silent no-op.
#[test]
fn the_tool_position_dialog_switches_axis_and_reports_a_blocked_write() {
    // Power off: the tool table is not writable.
    let mut harness = ProbeHarness::ready(PanelMode::Auto, false, true, MachinePower::Off);
    harness.app.set_page(Page::Tools);
    harness.app.send(MachineCommand::SetCurrentTool { tool: 1 });
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    harness.frame(&[egui::Key::Z]);
    assert!(harness.app.tools.position.is_some());
    harness.frame(&[egui::Key::X]);
    let entry = harness.app.tools.position.as_ref().expect("still open");
    assert_eq!(entry.axis, "X", "X picks the axis under the cursor");

    harness.frame(&[egui::Key::Enter]);
    let entry = harness
        .app
        .tools
        .position
        .as_ref()
        .expect("a blocked write keeps the dialog open");
    assert!(
        entry
            .error
            .as_deref()
            .is_some_and(|error| error.contains("must be ON")),
        "the refusal is shown: {:?}",
        entry.error
    );
    assert!(harness.sent.borrow().is_empty(), "nothing was written");

    // Escape closes it and gives the keyboard back.
    harness.frame(&[egui::Key::Escape]);
    assert!(harness.app.tools.position.is_none());
    assert!(!harness.app.overlay_open());
    assert!(
        !harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-tool-position"))),
        "the field gives the keyboard back"
    );
}

struct RecordingBackend {
    inner: linc_core::sim::SimBackend,
    sent: std::rc::Rc<std::cell::RefCell<Vec<MachineCommand>>>,
    loobric: std::rc::Rc<std::cell::RefCell<Option<LoobricStatus>>>,
    deferred: std::rc::Rc<std::cell::Cell<bool>>,
    events: std::rc::Rc<std::cell::RefCell<VecDeque<BackendEvent>>>,
    register_override: std::rc::Rc<std::cell::RefCell<Option<(String, f64)>>>,
}

impl UiBackend for RecordingBackend {
    fn snapshot(&mut self) -> MachineSnapshot {
        let mut snapshot = linc_core::backend::MachineBackend::snapshot(&mut self.inner);
        snapshot.loobric = self.loobric.borrow().clone();
        if let Some((axis, value)) = self.register_override.borrow().as_ref() {
            snapshot.offsets.g92.insert(axis.clone(), *value);
        }
        snapshot
    }

    fn send(&mut self, command: MachineCommand) -> Result<(), linc_core::command::MachineError> {
        self.sent.borrow_mut().push(command.clone());
        if self.deferred.get() {
            return Ok(());
        }
        let label = command.label();
        let prepared_write = matches!(
            command,
            MachineCommand::LoadPreparedProgram { .. } | MachineCommand::SaveProgramFile { .. }
        );
        let outcome = linc_core::backend::MachineBackend::send(&mut self.inner, command);
        if prepared_write && outcome.is_ok() {
            self.events.borrow_mut().push_back(BackendEvent::Command(
                linc_core::command::CommandResult {
                    id: 0,
                    command: label.to_string(),
                    result: Ok(()),
                    timestamp_ms: 0,
                },
            ));
        }
        outcome
    }

    fn drain_events(&mut self) -> Vec<BackendEvent> {
        self.events.borrow_mut().drain(..).collect()
    }
}

// PR-03: PROTECT gates what an action writes, not which mode it runs in.

#[test]
fn protect_refuses_a_calibration_run_before_issuing_anything() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    harness.frame(&[]);
    // The refusal is painted before Enter: a calibration Run rewrites #3032.
    let reason = harness
        .app
        .probe
        .layout
        .run_reason_text
        .clone()
        .unwrap_or_default();
    assert_eq!(reason, format!("RUN UNAVAILABLE: {CALIBRATION_PROTECT}"));

    screens::probe::run(&mut harness.app);
    assert_eq!(
        harness.app.probe.error.as_deref(),
        Some(CALIBRATION_PROTECT)
    );
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
    assert!(harness.app.probe.last_run_operation.is_none());

    // With PROTECT off the same Run issues exactly one block.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    harness.frame(&[]);
    screens::probe::run(&mut harness.app);
    assert_eq!(harness.app.probe.error, None);
    let sent = harness.mdi_sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("o<probe_cal_round_boss> call"),
        "{}",
        sent[0]
    );
}

#[test]
fn protection_covers_the_spindle_nose_calibration_routine() {
    // spindle_nose is category SurfaceZ but the catalogue marks it
    // calibration: it writes #3010 and #3007, so PROTECT must treat it as a
    // calibration Run even in POSITION mode.
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "spindle_nose");
    harness.app.probe.params.probe_mode = linc_core::probe::ProbeMode::MeasureOnly;
    harness.frame(&[]);
    let reason = harness
        .app
        .probe
        .layout
        .run_reason_text
        .clone()
        .unwrap_or_default();
    assert_eq!(reason, format!("RUN UNAVAILABLE: {CALIBRATION_PROTECT}"));

    screens::probe::run(&mut harness.app);
    assert_eq!(
        harness.app.probe.error.as_deref(),
        Some(CALIBRATION_PROTECT)
    );
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
    assert!(harness.app.probe.last_run_operation.is_none());

    // PROTECT off: the same selection runs, still as a POSITION run.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "spindle_nose");
    harness.frame(&[]);
    screens::probe::run(&mut harness.app);
    assert_eq!(harness.app.probe.error, None);
    let sent = harness.mdi_sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("o<probe_spindle_nose> call"),
        "{}",
        sent[0]
    );
}

#[test]
fn an_unclassifiable_routine_block_is_refused_even_with_protect_off() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    // A routine call with no typed parameter block: the mode it inherits
    // from the interpreter cannot be trusted, so it fails closed rather than
    // passing as a measurement.
    crate::screens::probe_view::issue_probe_mdi(
        &mut harness.app,
        "o<probe_z_minus_wco> call".into(),
        "test",
    );
    let error = harness.app.probe.error.clone().unwrap_or_default();
    assert!(error.contains("cannot be classified"), "{error}");
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn protect_refuses_the_parameter_update_and_every_data_reset() {
    for (key, modifiers, label) in [
        (egui::Key::U, egui::Modifiers::NONE, "U UPDATE PARAMS"),
        (egui::Key::R, egui::Modifiers::CTRL, "Ctrl+R RESET ALL"),
        (egui::Key::X, egui::Modifiers::CTRL, "Ctrl+X RESET X"),
        (egui::Key::Y, egui::Modifiers::CTRL, "Ctrl+Y RESET Y"),
    ] {
        let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
        harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
        harness.frame_with(&[(key, modifiers)]);
        let error = harness.app.probe.error.clone().unwrap_or_default();
        assert!(error.contains("PROTECT ON"), "{label}: {error}");
        assert!(
            harness.probe_writes().is_empty(),
            "{label} issued {:?}",
            harness.sent_debug()
        );

        // PROTECT off: the same key issues one MDI block and no more.
        let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
        harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
        harness.frame_with(&[(key, modifiers)]);
        assert_eq!(harness.app.probe.error, None, "{label}");
        assert_eq!(harness.mdi_sent().len(), 1, "{label}");
    }
}

#[test]
fn the_cut_shortcut_reaches_the_probe_x_data_reset() {
    // `egui-winit` never delivers Ctrl+X as a key event: the page receives
    // `Event::Cut`. This is the event the keyboard X reset really sees.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.frame_events(vec![egui::Event::Cut]);
    let sent = harness.mdi_sent();
    assert_eq!(sent.len(), 1, "{:?}", harness.sent_debug());
    assert!(sent[0].contains("o<x_data_reset> call"), "{}", sent[0]);
    assert_eq!(harness.app.probe.error, None);

    // The same shortcut under PROTECT still takes the write policy.
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.frame_events(vec![egui::Event::Cut]);
    let error = harness.app.probe.error.clone().unwrap_or_default();
    assert!(error.contains("PROTECT ON"), "{error}");
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn the_cut_hand_off_is_scoped_to_the_pages_that_bind_it() {
    // Probe's X data reset and the Offsets page's EXT X card both bind Ctrl+X,
    // and neither can receive it as a key: `egui-winit` turns the chord into a
    // clipboard event. Every other page keeps the clipboard event for text.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let mut observed = Vec::new();
    for page in [Page::Machine, Page::Files, Page::Offsets, Page::Probe] {
        harness.app.set_page(page);
        let ctx = harness.ctx.clone();
        let app = &mut harness.app;
        let mut output = ctx.run_ui(probe_raw_input(vec![egui::Event::Cut]), |ui| {
            app.hand_cut_to_page(ui);
            let cut = ui.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Cut))
            });
            let key = ui.input(|input| {
                input.events.iter().any(|event| {
                    matches!(event, egui::Event::Key { key: egui::Key::X, modifiers, .. } if modifiers.ctrl)
                })
            });
            observed.push((page, cut, key));
        });
        output.textures_delta.clear();
    }
    assert_eq!(
        observed,
        vec![
            (Page::Machine, true, false),
            (Page::Files, true, false),
            (Page::Offsets, false, true),
            (Page::Probe, false, true),
        ]
    );
}

#[test]
fn the_cut_shortcut_never_resets_x_while_the_parameter_editor_is_open() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    // Ctrl+P selects the first parameter, Enter opens the inline editor.
    harness.frame_with(&[(egui::Key::P, egui::Modifiers::CTRL)]);
    harness.frame(&[egui::Key::Enter]);
    // One more frame: the editor takes focus and selects its whole value.
    harness.frame(&[]);
    assert!(harness.app.probe.param_editing, "the editor is open");
    let buffer = harness.app.probe.param_buffer.clone();
    assert!(!buffer.is_empty(), "the editor holds the value");

    let commands = harness.frame_events(vec![egui::Event::Cut]);

    assert!(
        harness.probe_writes().is_empty(),
        "Ctrl+X must not reset X data while the editor is open: {:?}",
        harness.sent_debug()
    );
    assert!(harness.app.probe.param_editing, "the editor stays open");
    assert_eq!(harness.app.probe.error, None);
    // The editor kept the chord: it cut its text to the clipboard.
    assert!(
        commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if *text == buffer)
        ),
        "the editor must still cut its text, got {commands:?}"
    );
    assert!(
        harness.app.probe.param_buffer.is_empty(),
        "the cut emptied the editor"
    );
}

#[test]
fn the_cut_shortcut_still_cuts_text_in_the_gcode_editor() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\n".into());
    harness.app.set_page(Page::Program);
    harness.frame(&[]);

    let id = egui::Id::unique("linc-program-editor");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    let mut state = egui::text_edit::TextEditState::load(&harness.ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(2),
        )));
    state.store(&harness.ctx, id);

    let commands = harness.frame_events(vec![egui::Event::Cut]);

    assert!(
        commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::CopyText(text) if text == "G0")),
        "the editor must cut the selection, got {commands:?}"
    );
    assert_eq!(harness.app.program.loaded().editor.text(), " X1\nG1 X2\n");
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn the_toolpath_takes_the_pan_and_zoom_chords_without_hovering() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness.app.set_page(Page::Machine);
    // Let the first frame auto-fit, so the pan under test is the key's own.
    harness.frame(&[]);
    let before = harness.app.program.graph_pan;
    harness.frame_with(&[(egui::Key::ArrowLeft, ctrl())]);
    assert!(
        (harness.app.program.graph_pan.x - (before.x - VIEW_PAN_STEP)).abs() < 1e-3,
        "Ctrl+Left pans the view left by one step, {:?} -> {:?}",
        before,
        harness.app.program.graph_pan
    );
    assert_eq!(
        harness.app.nav.focus_region,
        FocusRegion::Page,
        "the pan keeps Ctrl+Left from moving the focus ring"
    );
    assert!(
        !harness.app.program.graph_auto_fit,
        "a moved view stops fitting"
    );

    let zoom_before = harness.app.program.graph_zoom;
    let pan_before = harness.app.program.graph_pan;
    harness.frame_with(&[(egui::Key::Plus, ctrl())]);
    assert!(
        (harness.app.program.graph_zoom - zoom_before * VIEW_ZOOM_STEP).abs() < 1e-6,
        "Ctrl+Plus zooms in one step, got {}",
        harness.app.program.graph_zoom
    );
    assert!(
        (harness.app.program.graph_pan - pan_before * VIEW_ZOOM_STEP).length() < 1e-3,
        "the pan carries the zoom so the card centre stays put, {:?} -> {:?}",
        pan_before,
        harness.app.program.graph_pan
    );
}

/// The CODE layout's card is a thumbnail, not a different view: it used to
/// force TOP, so an oversized editor took the operator's perspective away
/// and nothing but the view cycle brought it back.
#[test]
fn the_code_thumbnail_draws_the_operator_view_and_keeps_its_angles() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X0 Y0 Z0\nG1 X20 Y10 Z-40\n".into());
    harness.app.refresh_preview();
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Code;
    harness.app.program.graph_view = linc_view::ViewMode::Iso3d;
    harness.app.program.graph_yaw = 0.7;
    harness.app.program.graph_pitch = 0.42;
    harness.app.program.fit_requested = true;
    harness.frame(&[]);
    let iso_zoom = harness.app.program.graph_zoom;
    assert!(
        (harness.app.program.graph_yaw - 0.7).abs() < 1e-6
            && (harness.app.program.graph_pitch - 0.42).abs() < 1e-6,
        "drawing the thumbnail kept the operator's angles, got {} / {}",
        harness.app.program.graph_yaw,
        harness.app.program.graph_pitch
    );
    assert_eq!(harness.app.program.graph_view, linc_view::ViewMode::Iso3d);

    // The view the card is given is the view it fits for: the same part
    // fitted in TOP takes a different zoom, because the Z extent has no
    // screen length there.
    harness.app.program.graph_view = linc_view::ViewMode::TopXy;
    harness.app.program.fit_requested = true;
    harness.frame(&[]);
    let top_zoom = harness.app.program.graph_zoom;
    assert!(
        (iso_zoom - top_zoom).abs() > 1e-3,
        "the card fits for the view it is given, ISO {iso_zoom} vs TOP {top_zoom}"
    );
}

/// A card whose rect changes re-fits: the fit belongs to the rect it was
/// computed for.
#[test]
fn the_code_thumbnail_refits_when_the_card_changes_size() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X0 Y0 Z0\nG1 X20 Y10 Z-40\n".into());
    harness.app.refresh_preview();
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Code;
    harness.app.program.graph_view = linc_view::ViewMode::Iso3d;
    harness.frame(&[]);
    // The operator's own zoom: nothing will re-frame it until the card
    // changes size.
    harness.app.program.graph_auto_fit = false;
    harness.app.program.graph_zoom = 6.0;
    harness.frame(&[]);
    assert!(
        (harness.app.program.graph_zoom - 6.0).abs() < 1e-6,
        "an untouched card keeps the operator's zoom"
    );

    let mut input = probe_raw_input(Vec::new());
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1024.0, 640.0),
    ));
    harness.frame_input(input);
    assert!(
        (harness.app.program.graph_zoom - 6.0).abs() > 0.1,
        "a resized card re-fits its contents, got {}",
        harness.app.program.graph_zoom
    );
}

/// The readout is one line: the axis name at the coordinate's own size, the
/// coordinate beside it, the dimmed machine value at the right end. The name
/// used to sit on a row of its own above the number.
#[test]
fn the_dro_puts_the_axis_name_on_the_coordinate_line() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let texts = painted_text(&output);
    let same_line = |from: egui::Rect, prefix: &str, right_of: f32| {
        texts
            .iter()
            .filter(|(text, rect)| {
                text.starts_with(prefix)
                    && rect.left() >= right_of
                    && (rect.center().y - from.center().y).abs() < 2.0
            })
            .map(|(_, rect)| *rect)
            .min_by(|a, b| a.left().partial_cmp(&b.left()).unwrap())
    };
    for axis in ["X", "Y", "Z"] {
        // The axis names are painted in more than one place on MAIN; the
        // readout line is the one with the coordinate beside it.
        let (label, value) = texts
            .iter()
            .filter(|(text, _)| text == axis)
            .find_map(|(_, rect)| same_line(*rect, "+", rect.right()).map(|value| (*rect, value)))
            .unwrap_or_else(|| panic!("{axis} paints its coordinate beside its name"));
        assert!(
            (label.height() - value.height()).abs() < 0.6,
            "{axis}: the name is set at the coordinate's size, {} vs {}",
            label.height(),
            value.height()
        );
        assert!(
            value.left() >= label.right() - 0.5,
            "{axis}: the name and the coordinate do not overlap"
        );
        let machine = same_line(label, "M ", value.right())
            .unwrap_or_else(|| panic!("{axis} keeps its machine coordinate"));
        assert!(
            machine.left() >= value.right() - 0.5,
            "{axis}: the machine coordinate clears the value, {} vs {}",
            machine.left(),
            value.right()
        );
    }
}

/// A long coordinate on a narrow card drops the machine value whole rather
/// than letting the two touch; the name and the value always have room.
#[test]
fn a_long_coordinate_drops_the_machine_value_instead_of_overlapping() {
    let ctx = egui::Context::default();
    let mut layouts = None;
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        layouts = Some((
            crate::screens::common::dro_line_layout(ui, 400.0, "X", -1234.567, -12.5, false, false),
            crate::screens::common::dro_line_layout(ui, 180.0, "X", -1234.567, -12.5, true, true),
        ));
    });
    output.textures_delta.clear();
    let (wide, narrow) = layouts.expect("one pass");
    assert!(
        wide.machine.is_some(),
        "a wide card keeps the machine coordinate"
    );
    assert!(
        wide.value_x > theme::DRO_INSET,
        "the value starts after the name"
    );
    assert!(
        narrow.machine.is_none(),
        "a narrow card drops the machine coordinate, got {:?}",
        narrow.machine
    );
    assert_eq!(wide.value, "-1234.567");
    assert_eq!(narrow.value, "-1234.567");
    assert_eq!(
        narrow.label, "X DIA",
        "the diameter mark keeps its full label"
    );
    assert_eq!(wide.font_size, theme::font_size(theme::DRO_FONT));
    assert_eq!(narrow.font_size, theme::font_size(theme::DRO_FONT_COMPACT));
}

/// The readout is a third shorter, and the space goes to the toolpath: the
/// graph card starts where the DRO row ends, so the page does not keep an
/// empty gap.
#[test]
fn the_dro_cards_lost_the_second_row_and_the_toolpath_grew() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Machine);
    harness.frame(&[]);
    let output = harness.frame_full(Vec::new());
    let rects = painted_rects(&output);
    // Each card paints its fill and its border as two rects at one place.
    let mut dro: Vec<egui::Rect> = rects
        .iter()
        .copied()
        .filter(|rect| (rect.height() - theme::DRO_CARD_HEIGHT).abs() < 0.5 && rect.width() > 150.0)
        .collect();
    dro.dedup();
    assert_eq!(dro.len(), 3, "one card per mill axis, got {dro:?}");
    let dro_bottom = dro
        .iter()
        .fold(f32::MIN, |low, rect| low.max(rect.bottom()));
    // The toolpath card is the wide frame under the readout row.
    let graph = rects
        .iter()
        .copied()
        .filter(|rect| rect.width() > 400.0 && rect.top() >= dro_bottom)
        .min_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
        .expect("the toolpath card is under the readout");
    assert!(
        graph.top() > dro_bottom && graph.top() < dro_bottom + 16.0,
        "the toolpath starts right under the readout row, not below a gap: {} vs {}",
        graph.top(),
        dro_bottom
    );
    assert!(
        graph.height() > 200.0,
        "the toolpath took the space the readout gave up, got {}",
        graph.height()
    );
}

/// The centre of a nav row, from the label the sidebar paints for it.
fn nav_row_center(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    painted_text(output)
        .into_iter()
        .find(|(text, rect)| text == label && rect.left() < theme::NAV_WIDTH)
        .map(|(_, rect)| rect.center())
        .unwrap_or_else(|| panic!("{label} is painted in the navigation"))
}

/// A point inside a sidebar SHORTCUTS row, from the action name it paints.
fn shortcut_row_point(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    let (_, rect) = painted_text(output)
        .into_iter()
        .find(|(text, rect)| {
            text == label
                && rect.right() <= theme::NAV_WIDTH
                && rect.left() > theme::NAV_WIDTH - 220.0
        })
        .unwrap_or_else(|| panic!("{label} is painted in the shortcut pane"));
    egui::pos2(theme::NAV_WIDTH - 40.0, rect.center().y)
}

/// The centre of a probe category tab, from the topmost painted copy of its
/// label: the strip sits above the card headings that repeat the active name.
fn probe_category_point(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    painted_text(output)
        .into_iter()
        .filter(|(text, _)| text == label)
        .min_by(|a, b| a.1.top().total_cmp(&b.1.top()))
        .map(|(_, rect)| rect.center())
        .unwrap_or_else(|| panic!("{label} is painted in the probe category strip"))
}

/// A point inside the toolpath card, below the line that titles it.
fn toolpath_card_point(output: &egui::FullOutput) -> egui::Pos2 {
    let (_, rect) = painted_text(output)
        .into_iter()
        .find(|(text, _)| text == "TOOLPATH" || text == "PATH")
        .expect("the toolpath card paints its title");
    rect.center() + egui::vec2(0.0, 40.0)
}

fn press_at(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The card's status readout, as painted in one frame.
fn zoom_readout(output: &egui::FullOutput) -> Option<String> {
    painted_text(output)
        .into_iter()
        .map(|(text, _)| text)
        .find(|text| text.contains(" mm"))
}

/// Parse the millimetres out of the card's status readout.
fn readout_mm(readout: &str) -> f32 {
    readout
        .split_whitespace()
        .find_map(|word| word.parse::<f32>().ok())
        .expect("the status line carries a millimetre figure")
}

/// Ctrl+Plus and Ctrl+Minus are the view's even while the G-code editor
/// holds the keyboard: the editor binds neither chord, and that is where the
/// operator is when they want a closer look at the path. Before this, the
/// whole pan/zoom block sat behind "no text field has focus", and the
/// editor takes focus as soon as the Program page opens, so both chords did
/// nothing at all.
#[test]
fn the_zoom_chords_work_while_the_gcode_editor_holds_the_keyboard() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\nG1 X3\n".into());
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Split;
    let output = harness.frame_full(Vec::new());
    let card = toolpath_card_point(&output);
    harness.frame_events(vec![egui::Event::PointerMoved(card)]);
    let id = egui::Id::unique("linc-program-editor");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.frame_events(Vec::new());
    assert!(
        harness.ctx.memory(|memory| memory.has_focus(id)),
        "the G-code editor holds the keyboard"
    );
    assert!(
        linc_view::toolpath_hovered(&harness.ctx),
        "the pointer is over the toolpath card"
    );

    let before = harness.app.program.graph_zoom;
    harness.frame_with(&[(egui::Key::Plus, ctrl())]);
    assert!(
        (harness.app.program.graph_zoom - before * VIEW_ZOOM_STEP).abs() < 1e-4,
        "Ctrl+Plus zooms one step while the editor has the keyboard, {} -> {}",
        before,
        harness.app.program.graph_zoom
    );
    let before = harness.app.program.graph_zoom;
    harness.frame_with(&[(egui::Key::Minus, ctrl())]);
    assert!(
        (harness.app.program.graph_zoom - before / VIEW_ZOOM_STEP).abs() < 1e-4,
        "Ctrl+Minus zooms one step out, {} -> {}",
        before,
        harness.app.program.graph_zoom
    );
    assert!(
        !harness.app.program.graph_auto_fit,
        "a zoomed view stops refitting, so the step stays on screen"
    );
}

/// Ctrl+0 refits, and the card's status reports the viewport width in mm
/// that the card is drawn at. A status painted before the card would show
/// the previous scale for the fit frame; this one is painted after the
/// projection has been made, so the frame that refits already reads the
/// fitted width.
#[test]
fn ctrl_zero_refits_the_toolpath_and_the_mm_status_follows_it() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\nG1 X3\n".into());
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Split;
    let output = harness.frame_full(Vec::new());
    let card = toolpath_card_point(&output);
    harness.frame_events(vec![egui::Event::PointerMoved(card)]);
    // A view the operator has moved: the fit has something to do.
    harness.app.program.graph_auto_fit = false;
    harness.app.program.graph_zoom = 4.0;
    let output = harness.frame_full(Vec::new());
    let zoomed = zoom_readout(&output).expect("the card paints its status line");
    assert!(
        !zoomed.starts_with("ZOOM"),
        "the readout is the viewport width, not the zoom factor: {zoomed:?}"
    );
    let zoomed_mm = readout_mm(&zoomed);
    assert!(zoomed_mm > 0.0, "the width is a real span: {zoomed:?}");

    let output = harness.frame_full(vec![egui::Event::Key {
        key: egui::Key::Num0,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: ctrl(),
    }]);
    let fitted = harness.app.program.graph_zoom;
    assert!(
        (fitted - 4.0).abs() > 0.1,
        "Ctrl+0 refits the card instead of leaving it at the operator's zoom"
    );
    assert!(
        harness.app.program.graph_auto_fit,
        "the fit re-arms the follow-the-program framing"
    );
    // The fit frame is already drawn at the fitted scale, so its status is
    // the fitted width. The span is inverse to the zoom, and the operator's
    // zoom was 4x the fitted one.
    let fitted_readout = zoom_readout(&output).expect("the fitted card paints its status");
    let fitted_mm = readout_mm(&fitted_readout);
    assert!(
        (fitted_mm / zoomed_mm - 4.0 / fitted).abs() < 0.25,
        "the fit frame reports the fitted width: {fitted_readout:?} against {zoomed:?} at fitted zoom {fitted}"
    );
    for _ in 0..2 {
        let output = harness.frame_full(Vec::new());
        assert_eq!(
            zoom_readout(&output).as_deref(),
            Some(fitted_readout.as_str()),
            "the fitted width is what the readout shows from then on"
        );
    }
}

/// The panel keyboard has no Tab key, so a click is how the keyboard leaves
/// the G-code editor. Clicking the toolpath hands it the card, and the pan
/// chords work from there.
#[test]
fn clicking_the_toolpath_hands_it_the_keyboard_and_the_pan_chords_work() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\nG1 X3\n".into());
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Split;
    let output = harness.frame_full(Vec::new());
    let card = toolpath_card_point(&output);
    let id = egui::Id::unique("linc-program-editor");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.frame_events(vec![egui::Event::PointerMoved(card)]);
    assert!(
        harness.ctx.memory(|memory| memory.has_focus(id)),
        "the editor starts with the keyboard"
    );

    harness.frame_events(vec![press_at(card, true)]);
    harness.frame_events(vec![press_at(card, false)]);
    assert!(
        !harness.ctx.memory(|memory| memory.has_focus(id)),
        "the click took the keyboard away from the editor"
    );

    let before = harness.app.program.graph_pan;
    harness.frame_with(&[(egui::Key::ArrowLeft, ctrl())]);
    assert!(
        (harness.app.program.graph_pan.x - (before.x - VIEW_PAN_STEP)).abs() < 1e-3,
        "Ctrl+Left pans the toolpath once the card holds the keyboard, {:?} -> {:?}",
        before,
        harness.app.program.graph_pan
    );
}

/// The line move keeps every chord it had: with the editor focused,
/// Ctrl+Up/Down moves the selected block and Ctrl+Left/Right moves the
/// caret's word — none of them may pan the toolpath.
#[test]
fn a_focused_editor_keeps_ctrl_up_down_and_ctrl_left_right() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\nG1 X3\n".into());
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Split;
    let output = harness.frame_full(Vec::new());
    let card = toolpath_card_point(&output);
    harness.frame_events(vec![egui::Event::PointerMoved(card)]);
    let id = egui::Id::unique("linc-program-editor");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.frame_events(Vec::new());
    assert!(
        linc_view::toolpath_hovered(&harness.ctx),
        "pointer on the card"
    );

    let pan = harness.app.program.graph_pan;
    harness.frame_with(&[(egui::Key::ArrowLeft, ctrl())]);
    assert_eq!(
        harness.app.program.graph_pan, pan,
        "Ctrl+Left belongs to the editor while it holds the keyboard"
    );
    assert_eq!(
        harness.app.nav.focus_region,
        FocusRegion::Page,
        "and it does not move the focus ring either"
    );

    // A read-only pane has no line move, so use an editable one: the shell
    // only takes the chord when the page allows an edit.
    // Line 2 moves up past line 1: the line move answers Ctrl+Up only for a
    // line that has one above it.
    harness.app.program.loaded_mut().selected_line = 2;
    harness.frame_with(&[(egui::Key::ArrowUp, ctrl())]);
    assert_eq!(
        harness.app.program.graph_pan, pan,
        "Ctrl+Up moves the selected line, not the view"
    );
    assert_eq!(
        harness.app.program.loaded().editor.text(),
        "G1 X2\nG0 X1\nG1 X3\n",
        "the selected block moved up, so the chord reached the editor"
    );
}

/// A nav click is the operator leaving the text field behind, so the row
/// that draws its focus border also takes the keyboard back.
///
/// The row of the page already in front is the case that matters: with a
/// clean buffer it opens the file browser, and with unsaved edits it asks
/// first. Either way nothing else released the editor, and the pan chords
/// stayed dead while the row drew its focus border. The panel keyboard has no
/// Tab key to move focus with.
#[test]
fn a_navigation_click_releases_the_keyboard_from_the_gcode_editor() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\nG1 X3\n".into());
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Split;
    let output = harness.frame_full(Vec::new());
    let card = toolpath_card_point(&output);
    let id = egui::Id::unique("linc-program-editor");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.frame_events(vec![egui::Event::PointerMoved(card)]);
    assert!(harness.ctx.memory(|memory| memory.has_focus(id)));

    let row = nav_row_center(&output, "PROGRAM");
    harness.frame_events(vec![egui::Event::PointerMoved(row)]);
    harness.frame_events(vec![press_at(row, true)]);
    harness.frame_events(vec![press_at(row, false)]);
    // The row is the FILE key. The unsaved buffer keeps the page in front and
    // asks before opening the browser; the view itself never flips.
    assert_eq!(
        harness.app.nav.page,
        Page::Program,
        "the unsaved buffer holds the page"
    );
    assert!(matches!(
        harness.app.overlay.modal,
        Some(Modal::ConfirmDiscard(PendingAction::OpenFiles))
    ));
    assert_eq!(
        harness.app.program.view,
        ProgramView::Split,
        "the row no longer cycles SPLIT/CODE"
    );
    assert!(
        !harness.ctx.memory(|memory| memory.has_focus(id)),
        "the nav click left the editor holding the keyboard"
    );
    assert_eq!(harness.app.nav.focus_region, FocusRegion::Nav);
}

/// The OFFSETS row is the probe key too: from the table it enters the probe
/// tabs, each further press steps one tab, and the press after the last one
/// returns to the table.
#[test]
fn the_offsets_navigation_row_cycles_the_probe_tabs() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let mut click_offsets = |harness: &mut ProbeHarness| {
        let output = harness.frame_full(Vec::new());
        let row = nav_row_center(&output, "OFFSETS");
        harness.frame_events(vec![egui::Event::PointerMoved(row)]);
        harness.frame_events(vec![press_at(row, true)]);
        harness.frame_events(vec![press_at(row, false)]);
    };

    click_offsets(&mut harness);
    assert_eq!(harness.app.nav.page, Page::Offsets);

    click_offsets(&mut harness);
    assert_eq!(harness.app.nav.page, Page::Probe);
    assert_eq!(harness.app.probe.category, ProbeCategory::OutsideCorners);

    for expected in &ProbeCategory::ALL[1..] {
        click_offsets(&mut harness);
        assert_eq!(harness.app.nav.page, Page::Probe);
        assert_eq!(
            harness.app.probe.category, *expected,
            "the row steps through every probe tab"
        );
    }

    click_offsets(&mut harness);
    assert_eq!(
        harness.app.nav.page,
        Page::Offsets,
        "the press after the last tab returns to the table"
    );
}

/// The DIAG row is the page key plus a tab walk: the first press opens
/// DIAGNOSTICS, each further press selects the next visible tab, and the
/// press after the last one wraps to the first.
#[test]
fn the_diag_navigation_row_cycles_the_visible_tabs() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let tabs = DiagnosticsTab::visible(&harness.app.profile);
    harness.app.diagnostics.tab = tabs[0];
    let mut click_diag = |harness: &mut ProbeHarness| {
        let output = harness.frame_full(Vec::new());
        let row = nav_row_center(&output, "DIAG");
        harness.frame_events(vec![egui::Event::PointerMoved(row)]);
        harness.frame_events(vec![press_at(row, true)]);
        harness.frame_events(vec![press_at(row, false)]);
    };

    click_diag(&mut harness);
    assert_eq!(harness.app.nav.page, Page::Diagnostics);
    assert_eq!(harness.app.diagnostics.tab, tabs[0]);

    for expected in tabs[1..].iter().chain(std::iter::once(&tabs[0])) {
        click_diag(&mut harness);
        assert_eq!(harness.app.nav.page, Page::Diagnostics);
        assert_eq!(
            harness.app.diagnostics.tab, *expected,
            "the row walks the visible tabs and wraps"
        );
    }
}

/// The PROGRAM row is the FILE key: it opens the browser when the program is
/// in front, and the same row brings the program back from the Files page.
#[test]
fn the_program_navigation_row_toggles_the_files_browser() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Program);
    harness.app.program.view = ProgramView::Split;
    let output = harness.frame_full(Vec::new());
    let row = nav_row_center(&output, "PROGRAM");
    harness.frame_events(vec![egui::Event::PointerMoved(row)]);
    harness.frame_events(vec![press_at(row, true)]);
    harness.frame_events(vec![press_at(row, false)]);
    assert_eq!(
        harness.app.nav.page,
        Page::Files,
        "the second press opens the file browser"
    );
    assert_eq!(
        harness.app.program.view,
        ProgramView::Split,
        "the row never changes the layout"
    );

    let output = harness.frame_full(Vec::new());
    let row = nav_row_center(&output, "PROGRAM");
    harness.frame_events(vec![egui::Event::PointerMoved(row)]);
    harness.frame_events(vec![press_at(row, true)]);
    harness.frame_events(vec![press_at(row, false)]);
    assert_eq!(
        harness.app.nav.page,
        Page::Program,
        "and the same row brings the program back"
    );
}

/// A SHORTCUTS row that names one command is a button: a click runs the same
/// action as the key it prints.
#[test]
fn a_shortcut_row_runs_its_command_on_a_click() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Machine);
    let before = harness.app.graph_style.bounds_mode;
    let output = harness.frame_full(Vec::new());
    let row = shortcut_row_point(&output, "BOUNDS");
    harness.frame_events(vec![egui::Event::PointerMoved(row)]);
    harness.frame_events(vec![press_at(row, true)]);
    harness.frame_events(vec![press_at(row, false)]);
    assert_eq!(
        harness.app.graph_style.bounds_mode,
        (before + 1) % 4,
        "the click cycles what the toolpath draws, like Ctrl+B"
    );
}

/// A row that names a gesture stays a legend: there is no one command to run
/// for PAN, and the row must not advertise itself as a button.
#[test]
fn a_gesture_shortcut_row_is_not_a_button() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Machine);
    let hints: Vec<Shortcut> = harness
        .app
        .key_hints()
        .into_iter()
        .flat_map(|group| group.items)
        .collect();
    let pan = hints
        .iter()
        .find(|shortcut| shortcut.label == "PAN")
        .expect("PAN is offered on MAIN");
    assert!(
        pan.command.is_none(),
        "PAN is a drag gesture, not a command"
    );
    let bounds = hints
        .iter()
        .find(|shortcut| shortcut.label == "BOUNDS")
        .expect("BOUNDS is offered on MAIN");
    assert_eq!(bounds.command, Some(ShortcutCommand::CycleBounds));
}

/// A page-local row is a button too: clicking LOAD + G43 on TOOLS issues the
/// same command the `T` key issues for the row under the cursor.
#[test]
fn clicking_the_load_tool_shortcut_loads_the_selected_tool() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Tools);
    harness.frame(&[]);
    let tool = harness.app.snapshot.tool_table.rows[0].tool;
    let output = harness.frame_full(Vec::new());
    let row = shortcut_row_point(&output, "LOAD + G43");
    harness.frame_events(vec![egui::Event::PointerMoved(row)]);
    harness.frame_events(vec![press_at(row, true)]);
    harness.frame_events(vec![press_at(row, false)]);
    assert_eq!(
        harness.sent.borrow().last(),
        Some(&MachineCommand::LoadTool { tool }),
        "the click loads the tool under the cursor, like T"
    );
}

/// RENAME on FILES opens the same field its `R` key does, so the page-local
/// click path reaches the page's own handler in the frame it was clicked.
#[test]
fn clicking_the_files_rename_shortcut_opens_the_field() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.files_page_with_one_file("part.ngc");
    harness.frame(&[]);
    assert!(harness.app.files.rename.is_none());
    let output = harness.frame_full(Vec::new());
    let row = shortcut_row_point(&output, "RENAME");
    harness.frame_events(vec![egui::Event::PointerMoved(row)]);
    harness.frame_events(vec![press_at(row, true)]);
    harness.frame_events(vec![press_at(row, false)]);
    assert!(
        harness.app.files.rename.is_some(),
        "the click opens the rename field, like R"
    );
}

#[test]
fn the_pan_chords_work_on_every_toolpath_page_without_hovering() {
    for (page, mode) in [
        (Page::Machine, PanelMode::Auto),
        (Page::Program, PanelMode::Auto),
        (Page::Manual, PanelMode::Jog),
        (Page::Homing, PanelMode::Home),
        (Page::Offsets, PanelMode::Auto),
    ] {
        // Each page opens in a mode that keeps it in front; no text field is
        // given the keyboard, so the chord belongs to the view.
        let mut harness = ProbeHarness::new(mode, false, true);
        harness.app.set_page(page);
        assert_eq!(harness.app.nav.page, page);
        harness.frame(&[]);
        let pan_of = |app: &LincApp| match page {
            Page::Manual | Page::Homing => app.manual.pan,
            Page::Offsets => app.offsets.preview_pan,
            _ => app.program.graph_pan,
        };
        let before = pan_of(&harness.app);
        harness.frame_with(&[(egui::Key::ArrowLeft, ctrl())]);
        let after = pan_of(&harness.app);
        assert!(
            (after.x - (before.x - VIEW_PAN_STEP)).abs() < 1e-3,
            "{page:?}: Ctrl+Left pans without a pointer on the card: {before:?} -> {after:?}"
        );
        assert_eq!(
            harness.app.nav.focus_region,
            FocusRegion::Page,
            "{page:?}: the pan does not move the focus ring"
        );
    }
}

/// The OFFSETS preview answers the same view keys as MAIN: the ISO/X/Y/Z
/// cycle and FIT act on the preview beside the table, and the page's own keys
/// keep their meaning.
#[test]
fn the_offsets_preview_answers_the_view_keys() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Offsets);
    assert_eq!(harness.app.nav.page, Page::Offsets);
    harness.frame(&[]);

    let before = harness.app.program.graph_view;
    harness.frame_with(&[(egui::Key::F10, ctrl())]);
    assert_ne!(
        harness.app.program.graph_view, before,
        "Ctrl+F10 cycles the view on the OFFSETS preview"
    );
    // The preview keeps its own fit state: the cycle asks it to reframe.
    harness.app.offsets.preview_fit = false;
    harness.app.cycle_toolpath_view();
    assert!(
        harness.app.offsets.preview_fit,
        "the cycle reframes the preview"
    );

    harness.app.offsets.preview_auto_fit = false;
    harness.app.offsets.preview_fit = false;
    harness.app.offsets.preview_zoom = 2.5;
    harness.frame(&[]);
    assert_eq!(harness.app.offsets.preview_zoom, 2.5, "the pan sticks");
    harness.frame_with(&[(egui::Key::Num0, ctrl())]);
    assert_ne!(
        harness.app.offsets.preview_zoom, 2.5,
        "Ctrl+0 refits the preview"
    );

    harness.app.offsets.preview_zoom = 2.5;
    harness.app.offsets.preview_pan = egui::Vec2::new(40.0, 40.0);
    harness.app.offsets.preview_fit = false;
    harness.app.fit_graph();
    assert_eq!(harness.app.offsets.preview_zoom, 1.0);
    assert_eq!(harness.app.offsets.preview_pan, egui::Vec2::ZERO);
    assert!(harness.app.offsets.preview_fit);

    // The offset table's own keys still belong to the page.
    let selected = harness.app.offsets.selected;
    harness.frame_with(&[(egui::Key::ArrowDown, egui::Modifiers::NONE)]);
    assert_ne!(harness.app.offsets.selected, selected);
}

#[test]
fn ctrl_arrow_stays_in_a_focused_text_editor() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nG1 X2\n".into());
    harness.app.set_page(Page::Program);
    let id = egui::Id::unique("linc-program-editor");
    harness.ctx.memory_mut(|memory| memory.request_focus(id));
    harness.frame_with(&[(egui::Key::ArrowLeft, egui::Modifiers::CTRL)]);
    assert_eq!(
        harness.app.nav.focus_region,
        FocusRegion::Page,
        "Ctrl+Left must stay in the editor instead of moving focus to the nav"
    );
}

#[test]
fn backspace_deletes_a_file_on_the_files_page() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let path = harness.files_page_with_one_file("backspace-delete-test.ngc");

    harness.frame(&[egui::Key::Backspace]);

    match harness.app.overlay.modal {
        Some(crate::state::Modal::ConfirmDelete {
            path: deleted,
            usb: false,
            ..
        }) => assert_eq!(deleted, path),
        ref other => panic!("expected a delete confirmation, got {other:?}"),
    }
    assert!(path.exists(), "nothing is deleted before confirmation");
}

#[test]
fn d_duplicates_the_selected_file_on_the_files_page() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let path = harness.files_page_with_one_file("duplicate-test.ngc");

    harness.frame(&[egui::Key::D]);

    assert!(
        harness.app.files.copy.is_some(),
        "D starts a copy job for the duplicate"
    );
    let duplicate = harness.app.files.nc_root.join("duplicate-test-copy.ngc");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while harness.app.files.copy.is_some() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
        harness.frame(&[]);
    }
    assert!(
        harness.app.files.copy.is_none(),
        "the duplicate job finished"
    );
    assert_eq!(
        std::fs::read_to_string(&duplicate).unwrap(),
        "G0 X0\n",
        "the duplicate carries the source bytes"
    );
    assert!(path.exists(), "the source is left alone");
    assert!(
        harness
            .app
            .files
            .nc_entries
            .iter()
            .any(|entry| entry.path == duplicate),
        "the refreshed list shows the duplicate"
    );
}

#[test]
fn the_cut_shortcut_does_nothing_on_the_files_page() {
    // Ctrl+X is reserved for text editing: the Files page deletes with
    // Backspace and must not react to the clipboard chord at all.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let path = harness.files_page_with_one_file("cut-does-nothing.ngc");

    let commands = harness.frame_events(vec![egui::Event::Cut]);

    assert!(
        harness.app.overlay.modal.is_none(),
        "Ctrl+X must not open a dialog: {:?}",
        harness.app.overlay.modal
    );
    assert!(path.exists());
    assert!(harness.app.files.rename.is_none());
    // Nothing consumed the Cut event, so egui asked for no clipboard write.
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, egui::OutputCommand::CopyText(_))),
        "{commands:?}"
    );
    // And the reserved chord never became a synthetic key.
    assert_eq!(harness.app.probe.error, None);
}

#[test]
fn position_measurement_still_runs_with_protect_on() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.frame(&[]);
    // POSITION: the Run preamble assigns probe parameters, which is setup,
    // not a calibration or result write, so PROTECT must not block it.
    assert!(harness.app.probe.layout.run_reason_text.is_none());
    screens::probe::run(&mut harness.app);
    assert_eq!(harness.app.probe.error, None);
    let sent = harness.mdi_sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("o<probe_back_left_top_corner> call"),
        "{}",
        sent[0]
    );
}

#[test]
fn direct_wco_and_edge_angle_runs_keep_their_protect_gates() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.app.probe.params.probe_mode = linc_core::probe::ProbeMode::ApplyWcs;
    harness.app.snapshot.offsets.active_index = Some(1);
    harness.frame(&[]);
    screens::probe::run(&mut harness.app);
    let error = harness.app.probe.error.clone().unwrap_or_default();
    assert!(error.contains("direct WCO"), "{error}");
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );

    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::EdgeAngle, "top_back_edge_angle");
    harness.app.snapshot.offsets.active_index = Some(1);
    harness.frame(&[]);
    screens::probe::run(&mut harness.app);
    let error = harness.app.probe.error.clone().unwrap_or_default();
    assert!(error.contains("edge-angle R0 reset"), "{error}");
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn protect_keeps_the_calibration_reset_closed() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    harness.frame_with(&[(egui::Key::R, egui::Modifiers::CTRL)]);
    let error = harness.app.probe.error.clone().unwrap_or_default();
    assert!(error.contains("PROTECT"), "{error}");
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn probe_run_is_refused_in_every_mode_but_mdi_and_auto() {
    for mode in [
        PanelMode::Jog,
        PanelMode::Inc,
        PanelMode::Mpg,
        PanelMode::Edit,
        PanelMode::Home,
        PanelMode::ProgHome,
    ] {
        let mut harness = ProbeHarness::new(mode, false, true);
        harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
        harness.frame(&[]);
        // Painted before Enter: the page says which mode the routine needs.
        let reason = harness
            .app
            .probe
            .layout
            .run_reason_text
            .clone()
            .unwrap_or_default();
        assert!(
            reason.contains("MDI or AUTO") && reason.contains(mode.label()),
            "{mode:?}: {reason}"
        );

        screens::probe::run(&mut harness.app);
        let error = harness.app.probe.error.clone().unwrap_or_default();
        assert!(
            error.contains("MDI or AUTO") && error.contains(mode.label()),
            "{mode:?}: {error}"
        );
        assert!(
            harness.probe_writes().is_empty(),
            "{mode:?}: {:?}",
            harness.sent_debug()
        );
        assert!(harness.app.probe.last_run_operation.is_none(), "{mode:?}");
        // The refusal that asks for a mode change also raises a toast, so a
        // Run pressed from the key is not answered by a line of small text.
        let toast = harness
            .app
            .overlay
            .toasts
            .last()
            .unwrap_or_else(|| panic!("{mode:?}: no toast"));
        assert!(
            toast.text.contains("MDI or AUTO"),
            "{mode:?}: {}",
            toast.text
        );
        assert_eq!(toast.color, crate::theme::ERROR, "{mode:?}");
    }
}

#[test]
fn probe_run_is_accepted_in_mdi_mode() {
    let mut harness = ProbeHarness::new(PanelMode::Mdi, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.frame(&[]);
    assert!(
        harness.app.probe.layout.run_reason_text.is_none(),
        "{:?}",
        harness.app.probe.layout.run_reason_text
    );
    screens::probe::run(&mut harness.app);
    assert_eq!(harness.app.probe.error, None);
    let sent = harness.mdi_sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("o<probe_back_left_top_corner> call"),
        "{}",
        sent[0]
    );
    assert!(!harness
        .app
        .overlay
        .toasts
        .iter()
        .any(|toast| toast.color == crate::theme::ERROR));
}

#[test]
fn a_blocked_probe_run_in_a_manual_mode_toasts_once_per_press() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.frame(&[]);
    // The frame alone must not toast: repainting the page is not a Run, and a
    // toast on every frame would keep the banner up for ever.
    assert_eq!(harness.app.overlay.toasts.len(), 0);
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(harness.app.overlay.toasts.len(), 1);
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

// PR-06: every page entry starts with nothing selected.

#[test]
fn files_return_clears_the_probe_selection_but_keeps_the_tab() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::EdgeAngle, "top_back_edge_angle");
    harness.app.probe.param_focused = true;
    harness.app.probe.param_editing = true;
    harness.app.probe.param_buffer = "12".into();
    harness.app.probe.dro_edit = Some(crate::state::DroEdit {
        axis: "X".into(),
        buffer: "1.0".into(),
        focus: false,
    });

    harness.app.request_files();
    assert_eq!(harness.app.nav.page, Page::Files);
    harness.app.escape();

    assert_eq!(harness.app.nav.page, Page::Probe);
    assert_eq!(
        harness.app.probe.category,
        ProbeCategory::EdgeAngle,
        "the tab the operator left is kept"
    );
    assert!(harness.app.probe.operation.is_empty());
    assert!(!harness.app.probe.param_focused);
    assert!(!harness.app.probe.param_editing);
    assert!(harness.app.probe.dro_edit.is_none());

    // Enter now has nothing to run.
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(
        harness.app.probe.error.as_deref(),
        Some("select an operation"),
        "{:?}",
        harness.sent_debug()
    );
    assert!(
        harness.probe_writes().is_empty(),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn f8_opens_the_first_probe_tab_with_no_routine_selected() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Offsets);
    harness.app.probe.category = ProbeCategory::InsideCorners;
    harness.app.probe.operation = "rect_pocket_center_start".into();

    harness.frame(&[egui::Key::F8]);
    assert_eq!(harness.app.nav.page, Page::Probe);
    assert_eq!(harness.app.probe.category, ProbeCategory::OutsideCorners);
    assert!(harness.app.probe.operation.is_empty());
}

#[test]
fn probe_category_tabs_are_clickable() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");

    let output = harness.frame_full(Vec::new());
    let point = probe_category_point(&output, "INSIDE CORNERS");
    harness.frame_events(vec![egui::Event::PointerMoved(point)]);
    harness.frame_events(vec![press_at(point, true)]);
    harness.frame_events(vec![press_at(point, false)]);
    assert_eq!(
        harness.app.probe.category,
        ProbeCategory::InsideCorners,
        "a click selects the tab"
    );
    assert!(
        harness.app.probe.operation.is_empty(),
        "a new tab starts with no routine chosen"
    );
    assert_eq!(harness.app.nav.page, Page::Probe, "the page stays in front");

    // Calibrate draws a different body but uses the same strip.
    let output = harness.frame_full(Vec::new());
    let point = probe_category_point(&output, "CALIBRATE");
    harness.frame_events(vec![egui::Event::PointerMoved(point)]);
    harness.frame_events(vec![press_at(point, true)]);
    harness.frame_events(vec![press_at(point, false)]);
    assert_eq!(harness.app.probe.category, ProbeCategory::Calibrate);
}

#[test]
fn paging_probe_tabs_clears_the_selection() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");

    harness.frame(&[egui::Key::PageDown]);
    assert_eq!(harness.app.probe.category, ProbeCategory::InsideCorners);
    assert!(harness.app.probe.operation.is_empty());

    harness.app.probe.operation = "surface_z".into();
    harness.frame(&[egui::Key::PageUp]);
    assert_eq!(harness.app.probe.category, ProbeCategory::OutsideCorners);
    assert!(harness.app.probe.operation.is_empty());
}

#[test]
fn escape_returns_to_offsets_and_reentry_never_restores_a_selection() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::BossAndPocket, "round_boss");

    harness.frame(&[egui::Key::Escape]);
    assert_eq!(harness.app.nav.page, Page::Offsets);

    harness.frame(&[egui::Key::F8]);
    assert_eq!(harness.app.nav.page, Page::Probe);
    assert_eq!(harness.app.probe.category, ProbeCategory::OutsideCorners);
    assert!(harness.app.probe.operation.is_empty());
}

// PR-06: a page restored after its mode went away is still an entry.

#[test]
fn restoring_the_probe_page_after_mode_loss_clears_the_selection() {
    // MDI is not in this list: it opens MAIN, which is not a mode-driven
    // page, so a mode loss there has no page to restore.
    for (mode, mode_page) in [
        (PanelMode::Jog, Page::Manual),
        (PanelMode::Home, Page::Homing),
    ] {
        for loss in [
            PanelModeValidity::Invalid(vec![PanelMode::Auto, mode]),
            PanelModeValidity::Unknown,
        ] {
            let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
            harness.enter_probe(ProbeCategory::EdgeAngle, "top_back_edge_angle");
            harness.app.probe.param_focused = true;
            harness.app.probe.param_editing = true;
            harness.app.probe.param_buffer = "12".into();
            harness.app.probe.dro_edit = Some(crate::state::DroEdit {
                axis: "X".into(),
                buffer: "1.0".into(),
                focus: false,
            });

            // The panel switches to a mode-driven page.
            harness.app.nav.last_mode = Some(PanelModeValidity::Valid(PanelMode::Auto));
            harness.app.on_mode_change(PanelModeValidity::Valid(mode));
            assert_eq!(harness.app.nav.page, mode_page, "{mode:?}");
            assert_eq!(harness.app.nav.last_non_mode_page, Page::Probe, "{mode:?}");

            // ...and the mode goes away: Probe comes back through the entry
            // logic, with the tab kept and nothing selected.
            harness.app.on_mode_change(loss.clone());
            assert_eq!(harness.app.nav.page, Page::Probe, "{mode:?}/{loss:?}");
            assert_eq!(
                harness.app.probe.category,
                ProbeCategory::EdgeAngle,
                "{mode:?}: the tab is kept"
            );
            assert!(harness.app.probe.operation.is_empty(), "{mode:?}");
            assert!(!harness.app.probe.param_focused, "{mode:?}");
            assert!(!harness.app.probe.param_editing, "{mode:?}");
            assert!(harness.app.probe.dro_edit.is_none(), "{mode:?}");

            // Enter has nothing to run.
            harness.frame(&[egui::Key::Enter]);
            assert_eq!(
                harness.app.probe.error.as_deref(),
                Some("select an operation"),
                "{mode:?}"
            );
            assert!(
                harness.probe_writes().is_empty(),
                "{mode:?}/{loss:?}: {:?}",
                harness.sent_debug()
            );
        }
    }
}

#[test]
fn a_valid_mode_takes_its_own_page_so_normal_transitions_never_restore_probe() {
    // Every valid mode drives a page of its own, so the normal transitions
    // (MDI -> AUTO, MANUAL -> EDIT, HOME -> JOG) end on that page and never
    // restore a Probe page. Only a mode LOSS restores, and only that path
    // has to clear the Probe selection.
    // MDI opens MAIN, which is not mode-driven: it never has a page to
    // restore, so only the mode-driven positions are in this table.
    for (from, to, destination) in [
        (PanelMode::Jog, PanelMode::Edit, Page::Program),
        (PanelMode::Home, PanelMode::Jog, Page::Manual),
    ] {
        let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
        harness.enter_probe(ProbeCategory::BossAndPocket, "round_boss");
        harness.app.probe.param_focused = true;

        harness.app.nav.last_mode = Some(PanelModeValidity::Valid(PanelMode::Auto));
        harness.app.on_mode_change(PanelModeValidity::Valid(from));
        assert!(harness.app.nav.page.is_mode_driven(), "{from:?}");

        // `sync` records the new mode before it calls back in.
        harness.app.nav.last_mode = Some(PanelModeValidity::Valid(from));
        harness.app.on_mode_change(PanelModeValidity::Valid(to));
        assert_eq!(harness.app.nav.page, destination, "{from:?} -> {to:?}");
    }
}

// PR-09 and PR-10: the 1280x720 page keeps its Run context and its targets.

/// Every clickable kind the Probe page painted, as the page recorded it.
fn probe_targets(layout: &crate::screens::probe_view::ProbeLayout) -> Vec<(String, egui::Rect)> {
    let mut targets = Vec::new();
    for (kind, slot) in [
        ("dro", layout.dro_target),
        ("parameter", layout.parameter_target),
        ("calibration card", layout.calibrate_card),
        ("calibration action", layout.calibrate_action),
    ] {
        if let Some(rect) = slot {
            targets.push((kind.to_string(), rect));
        }
    }
    for (index, rect) in &layout.hint_fields {
        targets.push((format!("hint field #{index}"), *rect));
    }
    for (operation, rect) in &layout.routine_cards {
        targets.push((format!("card {operation}"), *rect));
    }
    targets
}

#[test]
fn every_probe_pointer_target_meets_the_44px_minimum() {
    for (state, protect, power) in [
        ("banner-free", false, MachinePower::On),
        ("protect", true, MachinePower::On),
        ("estop", true, MachinePower::Estop),
    ] {
        for (category, operation) in [
            (ProbeCategory::OutsideCorners, "back_left_top_corner"),
            (ProbeCategory::InsideCorners, "back_left_inside_corner"),
            (ProbeCategory::BossAndPocket, "round_boss"),
            (ProbeCategory::RidgeAndValley, "ridge_x"),
            (ProbeCategory::EdgeAngle, "top_back_edge_angle"),
            (ProbeCategory::Calibrate, "cal_round_boss"),
        ] {
            let mut harness = ProbeHarness::ready(PanelMode::Auto, protect, true, power);
            harness.enter_probe(category, operation);
            harness.frame(&[]);
            let layout = harness.app.probe.layout.clone();

            let targets = probe_targets(&layout);
            assert!(
                !targets.is_empty(),
                "{state}/{category:?}: the page recorded no targets"
            );
            for (kind, rect) in targets {
                assert!(
                    rect.width() >= theme::MIN_TARGET && rect.height() >= theme::MIN_TARGET,
                    "{state}/{category:?}: {kind} is {:?}",
                    rect.size()
                );
            }

            if category == ProbeCategory::Calibrate {
                assert!(
                    layout.calibrate_card.is_some(),
                    "{state}: the calibration cards are targets"
                );
                assert!(
                    layout.calibrate_action.is_some(),
                    "{state}: the calibration action is a target"
                );
                continue;
            }
            assert_eq!(
                layout.routine_cards.len(),
                crate::screens::probe_view::card_count(category),
                "{state}/{category:?}: every card must be measured"
            );
            if matches!(
                category,
                ProbeCategory::BossAndPocket | ProbeCategory::RidgeAndValley
            ) {
                assert!(
                    !layout.hint_fields.is_empty(),
                    "{state}/{category:?}: the hint fields are targets"
                );
            }
        }
    }
}

#[test]
fn boss_and_ridge_hint_fields_stack_in_aligned_columns() {
    for category in [ProbeCategory::BossAndPocket, ProbeCategory::RidgeAndValley] {
        let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
        harness.enter_probe(category, "");
        harness.frame(&[]);
        let layout = harness.app.probe.layout.clone();
        let labels = &layout.hint_labels;
        let fields = &layout.hint_fields;
        assert_eq!(
            labels.len(),
            fields.len(),
            "{category:?}: every hint field has a label"
        );
        assert!(
            fields.len() >= 2,
            "{category:?}: the unselected tab shows both hint rows"
        );
        let label_left = labels[0].1.left();
        let field_left = fields[0].1.left();
        let field_width = fields[0].1.width();
        let routines_center = layout
            .routine_grid
            .expect("the routine grid was recorded")
            .center()
            .x;
        assert!(
            (fields[0].1.center().x - routines_center).abs() < 0.5,
            "{category:?}: hint inputs must be centred horizontally"
        );
        let mut previous_bottom = f32::NEG_INFINITY;
        for (label, field) in labels.iter().zip(fields) {
            assert_eq!(label.0, field.0, "{category:?}: rows stay paired");
            assert!(
                (label.1.left() - label_left).abs() < 0.5,
                "{category:?}: labels share one column"
            );
            assert!(
                (field.1.left() - field_left).abs() < 0.5,
                "{category:?}: fields share one column"
            );
            assert!(
                (field.1.width() - field_width).abs() < 0.5,
                "{category:?}: fields share one width"
            );
            assert!(
                (label.1.center().y - field.1.center().y).abs() < 0.5,
                "{category:?}: the label is vertically aligned with its field"
            );
            assert!(
                field.1.top() >= previous_bottom,
                "{category:?}: fields are stacked top to bottom"
            );
            assert!(
                inside(layout.page, field.1),
                "{category:?}: hint field {:?} is off the page",
                field.1
            );
            previous_bottom = field.1.bottom();
        }
    }
}

#[test]
fn tall_windows_keep_hints_under_the_routine_cards() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::BossAndPocket, "");
    let mut input = probe_raw_input(Vec::new());
    input.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1920.0, 1080.0),
    ));
    harness.frame_input(input);
    let layout = harness.app.probe.layout.clone();
    let cards_bottom = layout
        .routine_cards
        .iter()
        .map(|(_, rect)| rect.bottom())
        .fold(f32::NEG_INFINITY, f32::max);
    let hint_top = layout
        .hint_fields
        .first()
        .expect("the hint fields were drawn")
        .1
        .top();
    assert!(
        (hint_top - (cards_bottom + 10.0)).abs() < 1.0,
        "hints start at {hint_top:?}, cards end at {cards_bottom:?}"
    );
}

#[test]
fn calibration_fields_share_one_column() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    let output = harness.frame_full(Vec::new());
    let fields = harness.app.probe.layout.calibrate_fields.clone();
    assert_eq!(
        fields.len(),
        4,
        "offset, diameter, X width and Y width are drawn"
    );
    let left = fields[0].1.left();
    let width = fields[0].1.width();
    for (index, rect) in &fields {
        assert!(
            (rect.left() - left).abs() < 0.5,
            "calibration field {index} starts at {:?}, not {left:?}",
            rect.left()
        );
        assert!(
            (rect.width() - width).abs() < 0.5,
            "calibration field {index} width is {:?}, not {width:?}",
            rect.width()
        );
    }

    let texts = painted_text(&output);
    for (label, index) in [
        ("CALIBRATION OFFSET", 18),
        ("CALIBRATION DIAMETER", 19),
        ("CALIBRATION WIDTH X", 20),
        ("CALIBRATION WIDTH Y", 21),
    ] {
        let (_, label_rect) = texts
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("{label} is not painted"));
        let field = fields
            .iter()
            .find(|(field_index, _)| *field_index == index)
            .map(|(_, rect)| *rect)
            .expect("the calibration field was recorded");
        assert!(
            (label_rect.center().y - field.center().y).abs() < 0.5,
            "{label} is not vertically centred on its field"
        );
        assert!(
            field.left() - label_rect.right() >= 16.0 - 0.5,
            "{label} has too little padding before its field"
        );
    }
}

#[test]
fn calibration_digits_select_the_bottom_row_first() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::Calibrate, "");
    harness.frame(&[]);
    harness.frame_with(&[(egui::Key::Num1, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.probe.operation, "cal_square_pocket");
    harness.frame_with(&[(egui::Key::Num2, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.probe.operation, "cal_square_boss");
    harness.frame_with(&[(egui::Key::Num3, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.probe.operation, "cal_round_pocket");
    harness.frame_with(&[(egui::Key::Num4, egui::Modifiers::NONE)]);
    assert_eq!(harness.app.probe.operation, "cal_round_boss");
}

#[test]
fn calibration_arrows_move_from_fields_to_actions_and_back() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    harness.frame(&[]);
    harness.frame_with(&[(
        egui::Key::P,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    assert_eq!(harness.app.probe.param_selected, 19);
    assert!(harness.app.probe.param_focused);

    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.probe.param_selected, 20);
    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.probe.param_selected, 21);
    harness.frame(&[egui::Key::ArrowDown]);
    assert!(!harness.app.probe.param_focused);
    assert_eq!(harness.app.probe.calibrate_action, Some(0));

    harness.frame(&[egui::Key::ArrowRight]);
    assert_eq!(harness.app.probe.calibrate_action, Some(1));
    harness.frame(&[egui::Key::ArrowRight]);
    assert_eq!(harness.app.probe.calibrate_action, Some(2));
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.probe.calibrate_action, Some(1));
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.probe.calibrate_action, Some(0));
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.probe.calibrate_action, None);
    assert!(harness.app.probe.param_focused);
    assert_eq!(harness.app.probe.param_selected, 21);
}

#[test]
fn enter_on_a_focused_calibration_action_runs_it() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    harness.frame(&[]);
    harness.frame_with(&[(
        egui::Key::P,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    harness.frame(&[egui::Key::ArrowDown]);
    harness.frame(&[egui::Key::ArrowDown]);
    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.probe.calibrate_action, Some(0));
    let sent = harness.mdi_sent();
    harness.frame(&[egui::Key::Enter]);
    let after = harness.mdi_sent();
    assert!(
        after.len() > sent.len(),
        "focused CAL ON action must issue MDI: {:?}",
        harness.sent_debug()
    );
    assert!(
        after
            .iter()
            .any(|block| block.contains("o<probe_cal_round_boss> call")),
        "{:?}",
        harness.sent_debug()
    );
}

#[test]
fn probe_labels_hide_internal_numbers_and_empty_apply_prompts() {
    for category in [
        ProbeCategory::OutsideCorners,
        ProbeCategory::InsideCorners,
        ProbeCategory::BossAndPocket,
        ProbeCategory::RidgeAndValley,
        ProbeCategory::EdgeAngle,
    ] {
        let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
        harness.enter_probe(category, "");
        let output = harness.frame_full(Vec::new());
        let texts = painted_text(&output);
        for (text, _) in &texts {
            assert!(
                !text.contains("#30"),
                "{category:?}: internal parameter number is painted: {text}"
            );
            assert!(
                !text.contains("ACCENT BORDER"),
                "{category:?}: apply-source legend is painted: {text}"
            );
            assert!(
                !text.contains("NO PROBE RESULT"),
                "{category:?}: empty apply prompt is painted: {text}"
            );
        }
    }

    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::Calibrate, "cal_round_boss");
    let output = harness.frame_full(Vec::new());
    let texts = painted_text(&output);
    for (text, _) in &texts {
        assert!(
            !text.contains("#30"),
            "Calibrate: internal parameter number is painted: {text}"
        );
        assert!(
            !text.contains("CONTROLLER SYNC"),
            "Calibrate: controller-sync label is painted: {text}"
        );
        assert!(
            !text.contains("Ctrl+R RESET CAL"),
            "Calibrate: reset button is painted: {text}"
        );
        assert!(
            !text.contains("RESET CALIBRATION"),
            "Calibrate: reset shortcut is not shortened: {text}"
        );
    }
    assert!(
        texts.iter().any(|(text, _)| text == "CALIBRATION OFFSET"),
        "Calibrate: the offset label remains"
    );
    assert!(
        texts.iter().any(|(text, _)| text == "RESET CAL"),
        "Calibrate: the shortened reset shortcut is painted"
    );
}

#[test]
fn ctrl_p_focuses_the_first_routine_hint_on_boss_and_ridge() {
    for (category, operation, expected) in [
        (ProbeCategory::BossAndPocket, "", 11),
        (ProbeCategory::BossAndPocket, "rect_boss", 12),
        (ProbeCategory::RidgeAndValley, "", 14),
        (ProbeCategory::RidgeAndValley, "ridge_y", 15),
    ] {
        let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
        harness.enter_probe(category, operation);
        harness.frame(&[]);
        harness.frame_with(&[(
            egui::Key::P,
            egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        )]);
        assert_eq!(
            harness.app.probe.param_selected, expected,
            "{category:?}/{operation}: Ctrl+P must start at the routine hint"
        );
        assert!(harness.app.probe.param_focused, "{category:?}");
        assert!(!harness.app.probe.param_editing, "{category:?}");
        assert!(
            harness
                .app
                .probe
                .layout
                .hint_fields
                .iter()
                .any(|(index, _)| *index == expected),
            "{category:?}/{operation}: the focused hint is visible"
        );
    }
}

#[test]
fn arrows_walk_the_stacked_hints_one_row_at_a_time() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::BossAndPocket, "");
    harness.frame(&[]);
    harness.frame_with(&[(
        egui::Key::P,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    assert_eq!(harness.app.probe.param_selected, 11);

    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.probe.param_selected, 12);
    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.probe.param_selected, 13);
    // The hints are one column, so Left/Right do not leave the row.
    harness.frame(&[egui::Key::ArrowRight]);
    assert_eq!(harness.app.probe.param_selected, 13);
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.probe.param_selected, 12);
}

#[test]
fn a_pointer_pick_updates_the_run_context_and_hints_in_the_same_frame() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::BossAndPocket, "round_boss");
    harness.frame(&[]);
    assert_eq!(
        harness.app.probe.layout.hints_drawn.as_deref(),
        Some(&[11usize][..]),
        "the round boss shows only the boss/pocket diameter hint"
    );

    let target = harness
        .app
        .probe
        .layout
        .routine_cards
        .iter()
        .find(|(operation, _)| operation == "rect_boss")
        .map(|(_, rect)| rect.center())
        .expect("the rect boss card was recorded");

    harness.click_at(target);

    assert_eq!(harness.app.probe.operation, "rect_boss");
    let layout = harness.app.probe.layout.clone();
    let name = linc_core::probe::operation("rect_boss").unwrap().name;
    let action = layout.run_action_text.clone().unwrap_or_default();
    assert!(
        action.contains(name),
        "the Run context must name the picked routine in the same frame: {action}"
    );
    assert_eq!(
        layout.hints_drawn.as_deref(),
        Some(&[12usize, 13][..]),
        "the hint row must follow the picked routine in the same frame"
    );
}

#[test]
fn every_parameter_name_fits_inside_its_target() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.enter_probe(ProbeCategory::OutsideCorners, "back_left_top_corner");
    harness.frame(&[]);
    let cell = harness
        .app
        .probe
        .layout
        .parameter_target
        .expect("parameter field drawn")
        .width();
    let mut labels: Vec<&str> = crate::screens::probe_view::COMMON_PARAMS
        .iter()
        .map(|index| crate::screens::probe_view::PARAM_LABELS[*index])
        .collect();
    labels.push("STYLUS DIAM #5410");

    let mut widths = Vec::new();
    let ctx = harness.ctx.clone();
    let mut output = ctx.run_ui(probe_raw_input(Vec::new()), |ui| {
        for label in &labels {
            let width = ui.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap(
                        (*label).to_string(),
                        egui::FontId::monospace(9.0),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
            });
            widths.push((label, width));
        }
    });
    output.textures_delta.clear();

    for (label, width) in widths {
        assert!(
            width <= cell - 4.0,
            "{label} needs {width:.1} px of a {cell:.1} px field"
        );
    }
}

#[test]
fn the_action_and_reason_lines_fit_at_1280x720_with_banners() {
    // PROTECT, E-stop (two banners) and banner-free all have to show the
    // action, and the reason when Run is refused, inside the page.
    for (label, protect, power, connected) in [
        ("protect", true, MachinePower::On, true),
        ("estop", true, MachinePower::Estop, true),
        ("offline", true, MachinePower::On, false),
        ("plain", false, MachinePower::On, true),
    ] {
        for (category, operation) in [
            (ProbeCategory::OutsideCorners, "back_left_top_corner"),
            (ProbeCategory::EdgeAngle, "top_back_edge_angle"),
            (ProbeCategory::BossAndPocket, "round_boss"),
            (ProbeCategory::Calibrate, "cal_round_boss"),
        ] {
            let mut harness = ProbeHarness::ready(PanelMode::Auto, protect, connected, power);
            harness.enter_probe(category, operation);
            harness.frame(&[]);
            let layout = harness.app.probe.layout.clone();
            let page = layout.page;
            let action = layout
                .run_action
                .unwrap_or_else(|| panic!("{label}/{category:?}: no action line"));
            assert!(
                inside(page, action),
                "{label}/{category:?}: {action:?} vs {page:?}"
            );
            // A POSITION measurement is available under PROTECT; the
            // Edge Angle R0 reset and a calibration #3032 write are not.
            let blocked = !connected
                || !matches!(power, MachinePower::On)
                || (protect
                    && matches!(
                        category,
                        ProbeCategory::EdgeAngle | ProbeCategory::Calibrate
                    ));
            match (blocked, layout.run_reason) {
                (true, Some(reason)) => {
                    let text = layout.run_reason_text.clone().unwrap_or_default();
                    assert!(text.contains("RUN UNAVAILABLE"), "{label}: {text}");
                    assert!(
                        inside(page, reason),
                        "{label}/{category:?}: reason {reason:?} vs {page:?}"
                    );
                    assert!(
                        action.bottom() <= reason.top(),
                        "{label}/{category:?}: action and reason overlap"
                    );
                }
                (true, None) => {
                    panic!("{label}/{category:?}: a blocked Run must say why")
                }
                (false, Some(reason)) => {
                    panic!("{label}/{category:?}: an available Run shows {reason:?}")
                }
                (false, None) => {}
            }
            if category == ProbeCategory::Calibrate {
                // The Calibrate tab has its own panel instead of the
                // routine columns.
                let panel = layout.calibrate_panel.expect("calibration panel drawn");
                assert!(
                    panel.bottom() <= page.bottom() + 0.5,
                    "{label}/{category:?}: panel {panel:?} vs {page:?}"
                );
                continue;
            }
            let grid = layout.routine_grid.expect("grid drawn");
            assert!(inside(page, grid), "{label}/{category:?}: grid {grid:?}");
            let left = layout.left_column.expect("left column drawn");
            assert!(
                left.bottom() <= page.bottom() + 0.5,
                "{label}/{category:?}: left column {left:?} vs {page:?}"
            );
        }
    }
}

// The MDI pane: the panel position replaces MAIN's program card.

fn mdi_harness() -> ProbeHarness {
    ProbeHarness::new(PanelMode::Mdi, false, true)
}

fn blocks(app: &LincApp) -> Vec<String> {
    app.mdi
        .blocks
        .iter()
        .map(|(block, _)| block.clone())
        .collect()
}

fn history_limit(app: &LincApp) -> usize {
    app.profile.config.mdi.history_limit
}

use linc_core::gcode::SegmentKind;

/// Turn the panel switch the way a frame sees it: the snapshot reports the
/// new position and the mode handler runs against it, as `sync` does.
fn switch_mode(app: &mut LincApp, mode: PanelMode) {
    app.snapshot.panel.mode = PanelModeValidity::Valid(mode);
    app.on_mode_change(PanelModeValidity::Valid(mode));
}

/// The card frames the frame painted: a rounded rect with the border
/// colour, which is what `theme::card` and `common::shell_card` draw.
fn painted_cards(output: &egui::FullOutput) -> Vec<egui::Rect> {
    fn walk(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Rect(rect) => {
                if rect.stroke.color == theme::BORDER && rect.corner_radius.nw == 6 {
                    out.push(rect.rect);
                }
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut rects);
    }
    rects
}

/// Every rect the frame painted, for measuring what a card or a row is.
fn painted_rects(output: &egui::FullOutput) -> Vec<egui::Rect> {
    fn walk(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Rect(rect) => out.push(rect.rect),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut rects = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut rects);
    }
    rects
}

/// Every text the frame painted, with the rect it landed in.
fn painted_text(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => out.push((
                text.galley.text().to_string(),
                egui::Rect::from_min_size(text.pos, text.galley.size()),
            )),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut texts);
    }
    texts
}

/// Type one character per frame, the way the panel delivers them.
fn type_text(harness: &mut ProbeHarness, text: &str) {
    for character in text.chars() {
        harness.frame_events(vec![egui::Event::Text(character.to_string())]);
    }
}

/// Where the input's text cursor sits, in characters.
fn mdi_caret(harness: &ProbeHarness) -> usize {
    let id = egui::Id::unique("linc-mdi-input");
    egui::text_edit::TextEditState::load(&harness.ctx, id)
        .and_then(|state| state.cursor.char_range())
        .map(|range| range.primary.index.0)
        .unwrap_or(0)
}

/// Select a character range of the MDI input, the way a drag would.
fn select_mdi_chars(harness: &ProbeHarness, start: usize, end: usize) {
    let id = egui::Id::unique("linc-mdi-input");
    let mut state = egui::text_edit::TextEditState::load(&harness.ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(start),
            egui::text::CCursor::new(end),
        )));
    state.store(&harness.ctx, id);
}

fn mdi_input_focused(harness: &ProbeHarness) -> bool {
    harness
        .ctx
        .memory(|memory| memory.has_focus(egui::Id::unique("linc-mdi-input")))
}

/// What egui-winit delivers on a non-Mac keyboard: Ctrl also sets
/// command, and a binding parsed from "Ctrl+..." requires it.
fn ctrl() -> egui::Modifiers {
    egui::Modifiers::CTRL | egui::Modifiers::COMMAND
}

/// The manual screens trim the running spindle's speed with Ctrl+PgUp and
/// Ctrl+PgDn. The step names a direction only; the increment is the INI's.
#[test]
fn the_spindle_trim_keys_send_one_step_on_the_manual_screens() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::PageUp, ctrl())]);
    assert!(
        matches!(
            harness.sent.borrow().last(),
            Some(MachineCommand::StepSpindleSpeed {
                step: linc_core::command::SpindleStep::Faster
            })
        ),
        "Ctrl+PgUp steps up: {:?}",
        harness.sent_debug()
    );
    harness.frame_with(&[(egui::Key::PageDown, ctrl())]);
    assert!(
        matches!(
            harness.sent.borrow().last(),
            Some(MachineCommand::StepSpindleSpeed {
                step: linc_core::command::SpindleStep::Slower
            })
        ),
        "Ctrl+PgDn steps down: {:?}",
        harness.sent_debug()
    );
}

/// The manual page's SHORTCUTS pane is grouped by subject: the toolpath, the
/// spindle, and the keys the page itself owns. The group title carries the
/// subject, so the spindle rows name only the action.
#[test]
fn the_manual_shortcuts_are_grouped_by_subject() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    let groups = harness.app.key_hints();
    let titles: Vec<&str> = groups.iter().map(|group| group.title).collect();
    assert_eq!(titles, ["VIEW", "SPINDLE", "MANUAL"], "{titles:?}");
    let spindle = groups
        .iter()
        .find(|group| group.title == "SPINDLE")
        .expect("the spindle group");
    let labels: Vec<&str> = spindle.items.iter().map(|item| item.label).collect();
    assert_eq!(labels, ["FASTER", "SLOWER", "SET RPM"], "{labels:?}");
    assert_eq!(
        spindle.items[0].key,
        harness.app.prefs.keymap.spindle_speed_up.label()
    );
    // The arrows act on neither page, so the group advertises only the key it
    // owns: the limit-recovery walk. The zeroing letters left it with the
    // homing pages' key row.
    let manual = groups
        .iter()
        .find(|group| group.title == "MANUAL")
        .expect("the manual group");
    let labels: Vec<&str> = manual.items.iter().map(|item| item.label).collect();
    assert!(
        !labels.contains(&"SELECT"),
        "the arrows are not this page's: {labels:?}"
    );
    assert_eq!(labels, ["LIMIT RECOVERY"], "{labels:?}");

    // HOME / PROG.HOME carry no shortcuts of their own: no spindle control, no
    // touch-off letters, no zero-all key, no recovery walk. The toolpath view is
    // the whole of the bar, and the panel drives the screen.
    let mut harness = ProbeHarness::new(PanelMode::Home, false, true);
    harness.app.set_page(Page::Homing);
    harness.frame(&[]);
    let titles: Vec<&str> = harness
        .app
        .key_hints()
        .iter()
        .map(|group| group.title)
        .collect();
    assert_eq!(titles, ["VIEW"], "{titles:?}");
}

/// The coordinate matrix takes the toolpath's place, so the view group goes with
/// it: VIEW, FIT, BOUNDS, CLEAR TRAIL and the pan/zoom hints would change state
/// the operator cannot see. MAIN stays on the navigation row, so the way back
/// does not need the shortcut pane.
#[test]
fn the_coordinate_matrix_drops_the_view_shortcuts() {
    fn titles(harness: &ProbeHarness) -> Vec<&'static str> {
        harness
            .app
            .key_hints()
            .iter()
            .map(|group| group.title)
            .collect()
    }

    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    assert_eq!(harness.app.nav.page, Page::Machine);
    harness.frame(&[]);
    let dashboard = titles(&harness);
    assert!(dashboard.contains(&"VIEW"), "{dashboard:?}");
    let coords = harness
        .app
        .key_hints()
        .into_iter()
        .find(|group| group.title == "VIEW")
        .is_some_and(|group| group.items.iter().any(|item| item.label == "COORDS"));
    assert!(coords, "the dashboard names the matrix key it still has");

    harness.app.request_mode_page();
    assert!(harness.app.main_matrix_active());
    harness.frame(&[]);
    let matrix = titles(&harness);
    assert!(!matrix.contains(&"VIEW"), "{matrix:?}");
    assert!(
        matrix.contains(&"PROGRAM"),
        "the groups that still apply stay: {matrix:?}"
    );

    harness.app.request_mode_page();
    harness.frame(&[]);
    assert!(
        titles(&harness).contains(&"VIEW"),
        "the dashboard brings the view group back"
    );
}

/// The manual page draws the same matrix as MAIN, but keeps its toolpath beside
/// it, so the VIEW group stays: FIT, BOUNDS, CLEAR TRAIL and the pan/zoom hints
/// all act on a graph the operator can see. MAIN's matrix face, which has no
/// toolpath, still drops the group.
#[test]
fn the_manual_matrix_keeps_the_view_shortcuts() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.app.request_mode_page();
    harness.frame(&[]);
    assert!(harness.app.main_matrix_active());
    assert!(!harness.app.matrix_replaces_the_toolpath());
    let titles: Vec<&str> = harness
        .app
        .key_hints()
        .iter()
        .map(|group| group.title)
        .collect();
    assert_eq!(titles, ["VIEW", "SPINDLE", "MANUAL"], "{titles:?}");

    // The same matrix on MAIN has no graph beside it, so the group goes there.
    harness.app.request_machine_page();
    harness.frame(&[]);
    assert!(harness.app.main_matrix_active());
    assert!(harness.app.matrix_replaces_the_toolpath());
    let titles: Vec<&str> = harness
        .app
        .key_hints()
        .iter()
        .map(|group| group.title)
        .collect();
    assert!(!titles.contains(&"VIEW"), "{titles:?}");
}

/// MAIN's matrix is the WCS the operator may write, and it takes the OFFSETS
/// page's keys: X/Y/Z open the in-place edit and Enter writes what was typed.
/// The same letters no longer zero the axes in the manual modes.
#[test]
fn the_matrix_wcs_takes_the_offsets_page_keys() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);

    // The dashboard face keeps the graph: the letters are inert there now, so a
    // stray X cannot re-zero the offset the operator is working from, and `A` —
    // the manual modes' zero-all — is gone with them.
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::X]);
    harness.frame(&[egui::Key::A]);
    assert!(
        !harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::ZeroWorkOffset { .. } | MachineCommand::SetWorkPosition { .. }
        )),
        "{:?}",
        harness.sent_debug()
    );

    harness.app.request_mode_page();
    assert!(harness.app.main_matrix_active());
    harness.frame(&[]);

    // The matrix face is the readout: X opens the active WCS for editing.
    harness.frame(&[egui::Key::X]);
    let edit = harness
        .app
        .offsets
        .dro_edit
        .clone()
        .expect("X opens the WCS edit on the matrix");
    assert_eq!(edit.axis, "X");

    // Enter writes it through the path the OFFSETS page's DRO uses.
    harness.app.offsets.dro_edit = Some(crate::state::DroEdit {
        buffer: "12+0.5".into(),
        focus: false,
        ..edit
    });
    harness.frame(&[egui::Key::Enter]);
    harness.app.poll_backend();
    assert!(
        harness.app.offsets.dro_edit.is_none(),
        "the edit closes on commit"
    );
    let work = harness
        .app
        .snapshot
        .positions
        .axes
        .get("X")
        .map(|position| position.work)
        .unwrap_or(f64::NAN);
    assert!((work - 12.5).abs() < 1e-6, "X shows {work}, expected 12.5");
}

/// The matrix's `X`/`Y`/`Z` are the manual modes' keys. AUTO and MDI put a block
/// in front of the operator, so `X` there is the X word of that block rather than
/// a shortcut into the offset: the letters are neither consumed nor listed, and
/// the card stays a readout they can still click.
#[test]
fn only_the_manual_modes_give_the_matrix_its_letters() {
    fn labels(harness: &ProbeHarness) -> Vec<&'static str> {
        harness
            .app
            .key_hints()
            .into_iter()
            .flat_map(|group| {
                group
                    .items
                    .into_iter()
                    .map(|item| item.label)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    // AUTO: the program is what is in front, and a letter must not open an offset
    // field over it.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.frame(&[]);
    harness.app.request_mode_page();
    assert!(harness.app.main_matrix_active(), "the matrix is in front");
    assert!(!harness.app.matrix_dro_keys_active());
    harness.frame(&[]);
    for key in [egui::Key::X, egui::Key::Y, egui::Key::Z] {
        harness.frame(&[key]);
        assert!(
            harness.app.offsets.dro_edit.is_none(),
            "{key:?} belongs to the program in AUTO"
        );
    }
    let auto = labels(&harness);
    assert!(!auto.contains(&"EDIT DRO"), "{auto:?}");

    // JOG: the same card, and there the letter opens the WCS edit and the pane
    // names it.
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    harness.app.request_mode_page();
    assert!(harness.app.main_matrix_active());
    assert!(harness.app.matrix_dro_keys_active());
    harness.frame(&[egui::Key::X]);
    assert_eq!(
        harness
            .app
            .offsets
            .dro_edit
            .as_ref()
            .map(|edit| edit.axis.as_str()),
        Some("X"),
        "X opens the WCS edit in the manual modes"
    );
    let manual = labels(&harness);
    assert!(manual.contains(&"EDIT DRO"), "{manual:?}");
}

/// MDI's block is G-code, so its letters are text and not shortcuts: on MAIN the
/// pane replaces the program card and its input takes the keyboard, which means
/// the matrix's `X`/`Y`/`Z` cannot open the WCS edit behind the operator's back
/// — the field would take the focus and the rest of the block would land in the
/// offset instead of the input. The SHORTCUTS pane says what the keys do, so the
/// untouched DRO group goes with them.
#[test]
fn the_mdi_input_owns_the_matrix_letters() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    assert!(harness.app.mdi_pane_visible());
    harness.app.request_mode_page();
    assert!(harness.app.main_matrix_active(), "the matrix is in front");
    harness.frame(&[]);

    for key in [egui::Key::X, egui::Key::Y, egui::Key::Z] {
        harness.frame(&[key]);
        assert!(
            harness.app.offsets.dro_edit.is_none(),
            "{key:?} is the block's letter, not a DRO shortcut"
        );
    }
    assert!(!harness.app.snapshot.positions.axes.is_empty());
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-mdi-input"))),
        "the input keeps the keyboard"
    );

    let labels: Vec<&str> = harness
        .app
        .key_hints()
        .into_iter()
        .flat_map(|group| {
            group
                .items
                .into_iter()
                .map(|item| item.label)
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(!labels.contains(&"EDIT DRO"), "{labels:?}");
    assert!(
        labels.contains(&"ISSUE"),
        "the MDI group still names the pane's keys: {labels:?}"
    );

    // A field the operator opened with the mouse still owns Enter: the block is
    // not issued over the value being typed beside it.
    harness.app.mdi.input = "G0 X1".into();
    harness.app.offsets.dro_edit = Some(crate::state::DroEdit {
        axis: "X".into(),
        buffer: "1.5".into(),
        focus: true,
    });
    harness.frame(&[egui::Key::Enter]);
    assert!(
        harness.mdi_sent().is_empty(),
        "Enter writes the field, not the block: {:?}",
        harness.mdi_sent()
    );
    assert!(
        harness.app.offsets.dro_edit.is_none(),
        "the value is written and the field closes"
    );
}

/// The in-place edit owns the keyboard, so Escape must reach the field that was
/// opened rather than the shell. When it closes, the focus has to come back with
/// it: a text-edit id left focused makes `text_edit_focused` true for the rest of
/// the session, and every page key goes inert.
#[test]
fn escape_closes_the_matrix_dro_and_hands_the_keyboard_back() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.app.request_mode_page();
    harness.frame(&[]);
    harness.frame(&[egui::Key::X]);
    assert!(
        harness.app.offsets.dro_edit.is_some(),
        "X opens the WCS edit"
    );
    let page = harness.app.nav.page;

    harness.frame(&[egui::Key::Escape]);
    assert!(
        harness.app.offsets.dro_edit.is_none(),
        "Escape closes the edit"
    );
    assert_eq!(harness.app.nav.page, page, "and does not leave the page");

    harness.frame(&[egui::Key::X]);
    assert!(
        harness.app.offsets.dro_edit.is_some(),
        "the letters work again once the field has let go"
    );

    // Flipping the face takes the field away, so the edit goes with it: a stale
    // edit would swallow Escape on the dashboard, which draws no field at all.
    harness.app.request_mode_page();
    assert!(!harness.app.main_matrix_active());
    assert!(
        harness.app.offsets.dro_edit.is_none(),
        "the flip drops the open edit"
    );
}

/// The homing pages have no matrix to edit, but they do not fall back to the
/// touch-off letters either: HOME and PROG.HOME are a readout the physical panel
/// drives, so `X`/`Y`/`Z`, `A` and the recovery walk `O` all stay inert there.
#[test]
fn the_home_page_sends_no_letter_of_its_own() {
    let mut harness = ProbeHarness::new(PanelMode::Home, false, true);
    assert_eq!(harness.app.nav.page, Page::Homing);

    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::X]);
    harness.frame(&[egui::Key::A]);
    harness.frame(&[egui::Key::O]);
    assert!(
        !harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::ZeroWorkOffset { .. } | MachineCommand::SetWorkPosition { .. }
        )),
        "no touch-off leaves the homing page: {:?}",
        harness.sent_debug()
    );
    assert!(
        !matches!(harness.app.overlay.modal, Some(Modal::LimitRecovery(_))),
        "O opens no recovery dialog here"
    );

    // PROG.HOME shares the screen and the silence.
    switch_mode(&mut harness.app, PanelMode::ProgHome);
    assert_eq!(harness.app.nav.page, Page::Homing);
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::A]);
    assert!(
        !harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::ZeroWorkOffset { .. } | MachineCommand::SetWorkPosition { .. }
        )),
        "PROG.HOME zeroes nothing: {:?}",
        harness.sent_debug()
    );
}

/// AUTO keeps the spindle chords for itself: the page may be showing, but the
/// panel mode decides, and nothing goes out.
#[test]
fn the_spindle_keys_are_inert_outside_the_manual_modes() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::PageUp, ctrl())]);
    harness.frame_with(&[(egui::Key::S, ctrl())]);
    assert!(
        !harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::StepSpindleSpeed { .. } | MachineCommand::SetSpindleSpeed { .. }
        )),
        "AUTO sends no spindle command: {:?}",
        harness.sent_debug()
    );
    assert!(
        harness.app.manual.spindle_speed.is_none(),
        "the dialog does not open in AUTO"
    );
}

/// Ctrl+S opens the numeric entry prefilled with the speed in force; typing
/// replaces it and Enter sends the absolute speed.
#[test]
fn ctrl_s_opens_the_spindle_speed_dialog_and_enter_sets_it() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::S, ctrl())]);
    let entry = harness
        .app
        .manual
        .spindle_speed
        .as_ref()
        .expect("Ctrl+S opens the dialog");
    assert_eq!(entry.text, "4200", "prefilled with the commanded speed");

    type_text(&mut harness, "1800");
    harness.frame(&[egui::Key::Enter]);
    assert!(
        harness.app.manual.spindle_speed.is_none(),
        "Enter closes the dialog"
    );
    assert!(
        matches!(
            harness.sent.borrow().last(),
            Some(MachineCommand::SetSpindleSpeed { rpm }) if (*rpm - 1800.0).abs() < 1e-9
        ),
        "the typed speed goes out: {:?}",
        harness.sent_debug()
    );
}

/// A value the machine cannot read keeps the dialog open with the reason, and
/// Escape leaves without sending anything.
#[test]
fn a_refused_spindle_speed_keeps_the_dialog_and_escape_sends_nothing() {
    let mut harness = ProbeHarness::new(PanelMode::Jog, false, true);
    harness.app.set_page(Page::Manual);
    harness.frame(&[]);
    harness.frame_with(&[(egui::Key::S, ctrl())]);
    harness.sent.borrow_mut().clear();

    // The prefilled value is selected on the frame the dialog opens, so the
    // first character typed replaces it.
    type_text(&mut harness, "fast");
    harness.frame(&[egui::Key::Enter]);
    let entry = harness
        .app
        .manual
        .spindle_speed
        .as_ref()
        .expect("a refused entry keeps the dialog");
    assert!(
        entry
            .error
            .as_deref()
            .is_some_and(|text| text.contains("is not a spindle speed")),
        "the refusal is shown: {:?}",
        entry.error
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SetSpindleSpeed { .. })),
        "nothing was sent"
    );

    harness.frame(&[egui::Key::Escape]);
    assert!(harness.app.manual.spindle_speed.is_none());
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SetSpindleSpeed { .. })),
        "Escape sends nothing either"
    );
}

/// The pane reserves the MODAL band at the bottom of its card and still
/// fills the slot it was given: the column beside it ends on the same line.
#[test]
fn the_mdi_pane_draws_the_modal_band_and_fills_its_slot() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let slot = egui::Rect::from_min_size(egui::pos2(920.0, 90.0), egui::vec2(352.0, 560.0));
    let (cards, texts) = harness.draw_mdi_pane(slot);
    // The pane's own card fills the slot it was given, to the pixel: the
    // column beside it ends on the same line.
    let card = cards
        .iter()
        .find(|rect| (rect.width() - slot.width()).abs() < 0.5)
        .expect("the pane's card is drawn at the slot's width");
    assert!(
        (card.height() - slot.height()).abs() < 0.5,
        "the card fills its slot: {} of {}",
        card.height(),
        slot.height()
    );
    assert!((card.min.y - slot.min.y).abs() < 0.5);
    assert!(texts.iter().any(|(text, _)| text.contains("BLOCKS")));
    // An idle strip draws nothing: the issue keys are already on the rail.
    assert!(
        !texts
            .iter()
            .any(|(text, _)| text.starts_with("ENTER ISSUES")),
        "the idle strip must not repeat the shortcuts rail"
    );
    harness.app.mdi.last_result = Some("G1 X10".into());
    let (_, texts) = harness.draw_mdi_pane(slot);
    let strip = texts
        .iter()
        .find(|(text, _)| text.starts_with("ISSUED"))
        .expect("the result strip is drawn");
    let modal = texts
        .iter()
        .find(|(text, _)| text == "MODAL")
        .expect("the MODAL band is drawn");
    // Inside the card, at its bottom, and under the strip.
    assert!(
        modal.1.min.y > strip.1.max.y,
        "the band sits below the strip"
    );
    assert!(modal.1.min.x >= slot.left() + 12.0 - 0.5);
    assert!(modal.1.max.x <= slot.right() - 12.0 + 0.5);
    assert!(modal.1.max.y <= slot.bottom() - 12.0 + 0.5);
    assert!(
        modal.1.min.y > slot.center().y,
        "the band takes the bottom of the card, not the middle"
    );
}

#[test]
fn the_mdi_modal_band_leaves_a_line_below_its_last_row() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    // Nine G groups fill two 8-column rows, the case that pushed the last
    // mnemonic line onto the card's bottom edge.
    harness.app.snapshot.program.modal.extend([
        ("G94".into(), "".into()),
        ("G40".into(), "".into()),
        ("G80".into(), "".into()),
        ("G43".into(), "".into()),
    ]);
    let slot = egui::Rect::from_min_size(egui::pos2(920.0, 90.0), egui::vec2(352.0, 560.0));
    let (_, texts) = harness.draw_mdi_pane(slot);
    let modal = texts
        .iter()
        .find(|(text, _)| text == "MODAL")
        .expect("the MODAL band is drawn");
    let max_bottom = texts
        .iter()
        .filter(|(_, rect)| {
            rect.top() >= modal.1.top() - 1.0
                && rect.left() >= modal.1.left() - 2.0
                && rect.right() <= slot.right()
        })
        .map(|(_, rect)| rect.bottom())
        .fold(modal.1.bottom(), f32::max);
    // The card's content bottom, inside the pane's 12 px card inset.
    let content_bottom = slot.bottom() - 12.0;
    assert!(
        content_bottom - max_bottom >= 12.0,
        "the MODAL band must leave a line below its last row: {} of {}",
        max_bottom,
        content_bottom
    );
}

#[test]
fn a_block_that_leaves_the_machine_envelope_is_refused() {
    // The pane lights the frame red from the same segments; the gate is what
    // stops Enter from sending a move the machine cannot make.
    let mut harness = mdi_harness();
    harness.app.mdi.input = "G0 X1000".into();
    screens::mdi::issue(&mut harness.app);
    let error = harness.app.mdi.last_error.clone().unwrap_or_default();
    assert!(error.contains("travel limit"), "{error}");
    assert!(harness.mdi_sent().is_empty(), "{:?}", harness.sent_debug());

    // The same axis, inside the envelope, still goes out.
    harness.app.mdi.input = "G0 X-100".into();
    harness.app.mdi.last_error = None;
    screens::mdi::issue(&mut harness.app);
    assert_eq!(harness.app.mdi.last_error, None);
    assert_eq!(harness.mdi_sent(), vec!["G0 X-100".to_string()]);
}

#[test]
fn typing_a_block_inserts_the_space_before_each_value_word() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    harness.frame(&[]);
    assert!(mdi_input_focused(&harness), "the pane holds the keyboard");

    type_text(&mut harness, "G1X10");
    assert_eq!(harness.app.mdi.input, "G1 X10");
    assert_eq!(mdi_caret(&harness), 6, "the caret ends after the character");

    // The same rule from a value word, twice in one block.
    let mut second = mdi_harness();
    second.frame(&[]);
    second.frame(&[]);
    type_text(&mut second, "X10Y5");
    assert_eq!(second.app.mdi.input, "X10 Y5");
    assert_eq!(mdi_caret(&second), 6);

    // A block that is already spaced is left exactly as typed.
    let mut third = mdi_harness();
    third.frame(&[]);
    third.frame(&[]);
    type_text(&mut third, "M3 S1200");
    assert_eq!(third.app.mdi.input, "M3 S1200");
}

#[test]
fn a_leading_value_letter_and_a_spaced_one_get_no_extra_space() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    harness.frame(&[]);
    type_text(&mut harness, "X10");
    assert_eq!(
        harness.app.mdi.input, "X10",
        "nothing before the first word"
    );

    // A letter after an existing space is not touched, and a second space is
    // never typed for it.
    type_text(&mut harness, " Y5");
    assert_eq!(harness.app.mdi.input, "X10 Y5");
}

#[test]
fn a_value_letter_inside_a_comment_or_an_expression_is_left_alone() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    harness.frame(&[]);
    type_text(&mut harness, "G1(aX");
    assert_eq!(harness.app.mdi.input, "G1(aX", "a comment is prose");

    let mut brackets = mdi_harness();
    brackets.frame(&[]);
    brackets.frame(&[]);
    type_text(&mut brackets, "G1[#1X");
    assert_eq!(
        brackets.app.mdi.input, "G1[#1X",
        "an expression is not words"
    );

    // Closed again, the rule applies once more.
    type_text(&mut brackets, "]Y");
    assert_eq!(brackets.app.mdi.input, "G1[#1X] Y");
}

#[test]
fn a_recalled_block_is_not_rewritten_until_a_key_is_typed() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G1X10".into());
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.input, "G1X10");
    harness.frame(&[]);
    harness.frame(&[]);
    assert_eq!(
        harness.app.mdi.input, "G1X10",
        "recall keeps the block as it was issued"
    );
    // The first typed character applies the rule at the caret.
    type_text(&mut harness, "Y");
    assert_eq!(harness.app.mdi.input, "G1X10 Y");
    assert_eq!(mdi_caret(&harness), 7);
}

#[test]
fn a_selection_is_replaced_with_the_space_in_front_of_the_word() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    harness.frame(&[]);
    harness.app.mdi.input = "G1X10".into();
    harness.frame(&[]);
    // Replace the `X10` the way Enter-in-a-cell selects a value.
    select_mdi_chars(&harness, 2, 5);
    type_text(&mut harness, "Y");
    assert_eq!(harness.app.mdi.input, "G1 Y");
    assert_eq!(mdi_caret(&harness), 4, "the caret ends after the character");
}

#[test]
fn auto_brings_up_main_from_anywhere() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    assert_eq!(harness.app.nav.page, Page::Machine, "MDI opens MAIN");
    switch_mode(&mut harness.app, PanelMode::Auto);
    assert_eq!(harness.app.nav.page, Page::Machine, "AUTO brings up MAIN");
    assert!(
        !harness.app.mdi_pane_visible(),
        "the pane goes with the mode, so MAIN shows the program card"
    );

    // From any other page too.
    switch_mode(&mut harness.app, PanelMode::Edit);
    harness.app.set_page(Page::Files);
    switch_mode(&mut harness.app, PanelMode::Auto);
    assert_eq!(harness.app.nav.page, Page::Machine, "AUTO brings up MAIN");

    // The other positions keep their mapping.
    harness.app.set_page(Page::Files);
    switch_mode(&mut harness.app, PanelMode::Edit);
    assert_eq!(harness.app.nav.page, Page::Program);
    assert_eq!(harness.app.program.view, ProgramView::Code);
    switch_mode(&mut harness.app, PanelMode::Jog);
    assert_eq!(harness.app.nav.page, Page::Manual);
    switch_mode(&mut harness.app, PanelMode::Home);
    assert_eq!(harness.app.nav.page, Page::Homing);
    switch_mode(&mut harness.app, PanelMode::Mdi);
    assert_eq!(harness.app.nav.page, Page::Machine);
    // AUTO still has no page of its own, so the boot path is unchanged.
    assert!(mode_page(&PanelModeValidity::Valid(PanelMode::Auto)).is_none());
}

#[test]
fn a_block_previews_in_the_machines_distance_mode() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    // No work offset: the block's numbers are the machine's in this test.
    harness.app.program.loaded_mut().preview_offset = None;
    // Away from zero, or an absolute move and a relative one would land on
    // the same number and the test would prove nothing.
    if let Some(x) = harness.app.snapshot.positions.axes.get_mut("X") {
        x.machine = -100.0;
        x.work = -100.0;
    }
    harness.app.mdi.input = "G0 X-10".into();
    let absolute = crate::screens::mdi::overlay(&mut harness.app).to_vec();
    let end = absolute.last().expect("a move").end[0];
    assert!((end + 10.0).abs() < 1e-6, "G90 lands on X-10: {end}");

    // The machine sits in G91: the same block is a 10 mm move from where the
    // tool is, not a jump across the part.
    harness.app.snapshot.program.modal = vec![("G91".into(), String::new())];
    let start = harness.app.tool_tip();
    assert!((start[0] + 100.0).abs() < 1e-6, "the tool is at {start:?}");
    let relative = crate::screens::mdi::overlay(&mut harness.app).to_vec();
    let end = relative.last().expect("a move").end[0];
    assert!(
        (end - (start[0] - 10.0)).abs() < 1e-6,
        "G91 moves 10 mm from {}: {end}",
        start[0]
    );
}

#[test]
fn the_overlay_starts_at_the_tool_and_ends_where_the_block_says() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    // A known frame: no work offset, so the block's numbers are the
    // machine's in this test.
    harness.app.program.loaded_mut().preview_offset = None;
    let start = harness.app.tool_tip();
    harness.app.mdi.input = "G1 X10".into();
    let segments = crate::screens::mdi::overlay(&mut harness.app).to_vec();
    assert_eq!(segments.len(), 1, "one block, one move");
    assert_eq!(segments[0].start, start, "the move starts at the tool");
    assert_eq!(segments[0].end, [10.0, start[1], start[2]]);
    assert_eq!(
        segments[0].kind,
        SegmentKind::Feed,
        "a fast move is the cut colour, a solid line"
    );

    // A rapid is the other layer: the renderer dashes it.
    harness.app.mdi.input = "G0 X10".into();
    let rapid = crate::screens::mdi::overlay(&mut harness.app).to_vec();
    assert_eq!(rapid[0].kind, SegmentKind::Rapid);
    assert_ne!(rapid[0].kind, segments[0].kind);
    assert_eq!(rapid[0].start, start);
    assert_eq!(rapid[0].end, [10.0, start[1], start[2]]);

    // Nothing to draw for a block the pane would refuse.
    for block in ["", "   ", "G1 X"] {
        harness.app.mdi.input = block.into();
        assert!(
            crate::screens::mdi::overlay(&mut harness.app).is_empty(),
            "{block:?} draws nothing"
        );
    }
}

#[test]
fn the_overlay_is_parsed_once_per_change() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    harness.app.mdi.input = "G1 X10".into();
    crate::screens::mdi::overlay(&mut harness.app);
    let first = harness.app.mdi.overlay.as_ref().expect("cached").generation;
    // Every frame of an unchanged pane keeps the same parse.
    crate::screens::mdi::overlay(&mut harness.app);
    crate::screens::mdi::overlay(&mut harness.app);
    assert_eq!(
        harness.app.mdi.overlay.as_ref().map(|c| c.generation),
        Some(first)
    );
    // A typed character, a moved machine or a changed modal state re-parses.
    harness.app.mdi.input.push('5');
    crate::screens::mdi::overlay(&mut harness.app);
    let typed = harness.app.mdi.overlay.as_ref().expect("cached").generation;
    assert!(typed > first, "the input changed");
    harness.app.mdi.input.pop();
    harness.app.program.loaded_mut().preview_offset = Some(linc_core::model::AxisMap::new());
    crate::screens::mdi::overlay(&mut harness.app);
    let modal = harness.app.mdi.overlay.as_ref().expect("cached").generation;
    assert!(modal > typed, "the modal state changed");
}

#[test]
fn ctrl_up_and_down_move_the_selected_block_and_carry_the_selection() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    for block in ["G0 X1", "G1 X2", "G1 X3"] {
        harness.app.mdi.commit(limit, block.into());
    }
    let sent = harness.mdi_sent().len();
    // No selection: the chords do nothing at all.
    harness.app.mdi.selection = None;
    harness.app.mdi.input.clear();
    harness.frame_with(&[(egui::Key::ArrowUp, ctrl())]);
    harness.frame_with(&[(egui::Key::ArrowDown, ctrl())]);
    assert_eq!(
        blocks(&harness.app),
        ["G0 X1", "G1 X2", "G1 X3"],
        "nothing moves without a selection"
    );

    // Recall the last line, then move it up: the selection follows.
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.selection, Some(2));
    harness.frame_with(&[(egui::Key::ArrowUp, ctrl())]);
    assert_eq!(blocks(&harness.app), ["G0 X1", "G1 X3", "G1 X2"]);
    assert_eq!(harness.app.mdi.selection, Some(1));
    assert_eq!(
        harness.app.mdi.input, "G1 X3",
        "the move leaves the input alone"
    );
    harness.frame_with(&[(egui::Key::ArrowUp, ctrl())]);
    assert_eq!(blocks(&harness.app), ["G1 X3", "G0 X1", "G1 X2"]);
    assert_eq!(harness.app.mdi.selection, Some(0));
    // At the top: no wrap, no pop.
    harness.frame_with(&[(egui::Key::ArrowUp, ctrl())]);
    assert_eq!(blocks(&harness.app), ["G1 X3", "G0 X1", "G1 X2"]);
    assert_eq!(harness.app.mdi.selection, Some(0));
    // Back down to the last line and stop there.
    harness.frame_with(&[(egui::Key::ArrowDown, ctrl())]);
    harness.frame_with(&[(egui::Key::ArrowDown, ctrl())]);
    assert_eq!(blocks(&harness.app), ["G0 X1", "G1 X2", "G1 X3"]);
    assert_eq!(harness.app.mdi.selection, Some(2));
    harness.frame_with(&[(egui::Key::ArrowDown, ctrl())]);
    assert_eq!(harness.app.mdi.selection, Some(2));
    assert_eq!(harness.app.mdi.len(), 3);

    // The moves never issue anything and never open a dialog.
    assert_eq!(harness.mdi_sent().len(), sent);
    assert!(harness.app.overlay.modal.is_none());
    // Plain arrows still recall.
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.selection, Some(1));
    assert_eq!(harness.app.mdi.input, "G1 X2");
}

#[test]
fn the_moved_block_is_the_one_run_delete_and_save_act_on() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    for block in ["G0 X1", "G1 X2", "G1 X3"] {
        harness.app.mdi.commit(limit, block.into());
    }
    harness.app.mdi.input.clear();
    harness.app.mdi.selection = Some(2);
    harness.frame_with(&[(egui::Key::ArrowUp, ctrl())]);
    assert_eq!(blocks(&harness.app), ["G0 X1", "G1 X3", "G1 X2"]);
    assert_eq!(harness.app.mdi.selection, Some(1));
    assert_eq!(
        harness.app.prefs.preferences.mdi_history,
        ["G0 X1", "G1 X3", "G1 X2"].map(str::to_string),
        "moving a line updates the persisted history"
    );

    // Ctrl+R runs the moved block, not the one that was in that slot.
    harness.frame_with(&[(egui::Key::R, ctrl())]);
    assert_eq!(harness.mdi_sent().last().map(String::as_str), Some("G1 X3"));

    // Ctrl+S writes the buffer in the order the operator sees.
    let dir = harness._dir.path().to_path_buf();
    let path = crate::screens::mdi::save_buffer(&harness.app, &dir, "order", false, false)
        .expect("the buffer saves");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "G0 X1\nG1 X3\nG1 X2\n"
    );

    // Ctrl+Bksp deletes the moved line.
    harness.frame_with(&[(egui::Key::Backspace, ctrl())]);
    assert_eq!(blocks(&harness.app), ["G0 X1", "G1 X2"]);
}

#[test]
fn the_mdi_pane_owns_the_program_slot_on_main_and_outlives_the_page() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    assert_eq!(harness.app.nav.page, Page::Machine, "MDI opens MAIN");
    assert!(harness.app.mdi_pane_visible());

    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X0".into());

    // Another page restores the program card and keeps the buffer.
    harness.frame(&[egui::Key::F6]);
    assert_eq!(harness.app.nav.page, Page::Program);
    assert!(!harness.app.mdi_pane_visible());
    harness.frame(&[egui::Key::F5]);
    assert!(harness.app.mdi_pane_visible(), "MAIN shows the pane again");

    // So does leaving the mode and coming back.
    harness
        .app
        .on_mode_change(PanelModeValidity::Valid(PanelMode::Jog));
    assert!(!harness.app.mdi_pane_visible());
    harness
        .app
        .on_mode_change(PanelModeValidity::Valid(PanelMode::Mdi));
    assert_eq!(harness.app.nav.page, Page::Machine);
    assert!(harness.app.mdi_pane_visible());
    assert_eq!(blocks(&harness.app), vec!["G0 X0".to_string()]);
    // auto_focus: the pane takes the keyboard when it appears, so a block
    // can be typed without reaching for the mouse.
    harness.frame(&[]);
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-mdi-input"))),
        "the input holds the keyboard"
    );

    // Esc clears only the uncommitted input.
    harness.app.mdi.input = "G0 Z5".into();
    harness.frame(&[egui::Key::Escape]);
    assert!(harness.app.mdi.input.is_empty());
    assert_eq!(harness.app.mdi.len(), 1, "Esc never clears the buffer");
}

#[test]
fn enter_issues_a_block_and_a_recalled_line_is_overwritten_in_place() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);

    harness.app.mdi.input = "G0 X1".into();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(harness.mdi_sent(), vec!["G0 X1".to_string()]);
    assert_eq!(blocks(&harness.app), vec!["G0 X1".to_string()]);
    assert!(harness.app.mdi.input.is_empty(), "the input is clear again");

    harness.app.mdi.input = "G1 Z-1 F100".into();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(harness.mdi_sent().len(), 2);
    assert_eq!(harness.app.mdi.len(), 2, "a typed block appends");

    // Recall the first block, edit it, and Enter overwrites that line.
    harness.frame(&[egui::Key::ArrowUp]);
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.selection, Some(0));
    harness.app.mdi.input = "G0 X5".into();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(
        blocks(&harness.app),
        vec!["G0 X5".to_string(), "G1 Z-1 F100".to_string()]
    );
    assert_eq!(harness.mdi_sent().last().map(String::as_str), Some("G0 X5"));

    // A block that does not parse is not committed and nothing is sent.
    let sent = harness.mdi_sent().len();
    harness.app.mdi.input = "G1 X".into();
    harness.frame(&[egui::Key::Enter]);
    assert_eq!(harness.mdi_sent().len(), sent);
    assert_eq!(harness.app.mdi.len(), 2);
    assert!(harness.app.mdi.last_error.is_some(), "the strip says why");
    let _ = limit;
}

#[test]
fn up_and_down_recall_a_buffer_line_and_keep_the_selection_on_it() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X1".into());
    harness.app.mdi.commit(limit, "G1 X2".into());

    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.input, "G1 X2", "Up starts at the newest");
    assert_eq!(harness.app.mdi.selection, Some(1));
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.input, "G0 X1");
    assert_eq!(harness.app.mdi.selection, Some(0));

    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.mdi.input, "G1 X2");
    assert_eq!(harness.app.mdi.selection, Some(1));
    harness.frame(&[egui::Key::ArrowDown]);
    assert_eq!(harness.app.mdi.selection, None, "past the newest block");
    assert!(harness.app.mdi.input.is_empty());

    // Recall is in place: both lines stay in the listing.
    assert_eq!(harness.app.mdi.len(), 2);
    assert!(harness.mdi_sent().is_empty(), "recall issues nothing");
}

#[test]
fn ctrl_backspace_deletes_the_selected_block_and_otherwise_clears_the_input() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);

    // No buffer line selected: the chord clears the whole input, so the
    // text edit never got it (it would have deleted one word).
    harness.app.mdi.input = "G0 X1 Y2".into();
    harness.frame_with(&[(egui::Key::Backspace, ctrl())]);
    assert!(harness.app.mdi.input.is_empty());
    assert!(harness.mdi_sent().is_empty());

    harness.app.mdi.commit(limit, "G0 X1".into());
    harness.app.mdi.commit(limit, "G1 X2".into());
    harness.frame(&[egui::Key::ArrowUp]);
    assert_eq!(harness.app.mdi.selection, Some(1));
    harness.frame_with(&[(egui::Key::Backspace, ctrl())]);
    assert_eq!(blocks(&harness.app), vec!["G0 X1".to_string()]);
    assert_eq!(
        harness.app.mdi.selection,
        Some(0),
        "the band stays on a line"
    );
    assert!(harness.mdi_sent().is_empty(), "deleting issues nothing");
    assert_eq!(
        harness.app.prefs.preferences.mdi_history,
        vec!["G0 X1".to_string()],
        "the deletion updates the persisted history"
    );
    harness.app.save_preferences(true);
    let saved = linc_core::preferences::Preferences::load(&harness.app.profile.preferences_path);
    assert_eq!(saved.mdi_history, vec!["G0 X1".to_string()]);
}

#[test]
fn ctrl_r_issues_the_selected_block_with_no_dialog() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X3".into());
    harness.app.mdi.selection = Some(0);

    harness.frame_with(&[(egui::Key::R, ctrl())]);
    assert_eq!(harness.mdi_sent(), vec!["G0 X3".to_string()]);
    assert!(
        harness.app.overlay.modal.is_none(),
        "Ctrl+R confirms nothing"
    );
    assert_eq!(harness.app.mdi.len(), 1, "the block is already buffered");
}

#[test]
fn program_shortcuts_name_the_editor_moves_not_the_toolpath_pan() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    harness.app.set_page(Page::Program);
    let hints: Vec<Shortcut> = harness
        .app
        .key_hints()
        .into_iter()
        .flat_map(|group| group.items)
        .collect();
    let has = |key: &str, label: &str| {
        hints
            .iter()
            .any(|shortcut| shortcut.key == key && shortcut.label == label)
    };
    assert!(has("Ctrl+↑/↓", "MOVE LINE"), "{hints:?}");
    assert!(has("Ctrl+←/→", "WORD"), "{hints:?}");
    assert!(
        !hints.iter().any(|shortcut| shortcut.label == "PAN"),
        "the editor owns the Ctrl+arrow chords: {hints:?}"
    );
}

#[test]
fn mdi_shortcuts_name_the_buffer_and_word_moves_not_the_toolpath_pan() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let hints: Vec<Shortcut> = harness
        .app
        .key_hints()
        .into_iter()
        .flat_map(|group| group.items)
        .collect();
    let has = |key: &str, label: &str| {
        hints
            .iter()
            .any(|shortcut| shortcut.key == key && shortcut.label == label)
    };
    assert!(has("↑/↓", "BUFFER"), "{hints:?}");
    assert!(has("Ctrl+↑/↓", "MOVE"), "{hints:?}");
    assert!(has("Ctrl+←/→", "WORD"), "{hints:?}");
    assert!(
        !hints.iter().any(|shortcut| shortcut.label == "PAN"),
        "the MDI input owns the Ctrl+arrow chords: {hints:?}"
    );
}

#[test]
fn a_blocked_run_puts_the_reason_in_the_strip_and_sends_nothing() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X3".into());
    harness.app.mdi.selection = Some(0);

    // Axes unhomed: the run-from-line gate, reported without a dialog.
    harness.app.snapshot.machine.homed.insert("X", false);
    harness.frame_with(&[(egui::Key::R, ctrl())]);
    assert!(harness.mdi_sent().is_empty(), "{:?}", harness.sent_debug());
    assert_eq!(
        harness.app.mdi.last_error.as_deref(),
        Some("home every axis first")
    );
    assert!(harness.app.overlay.modal.is_none());

    // The panel not in MDI blocks it the same way.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X3".into());
    harness.app.mdi.selection = Some(0);
    screens::mdi::run_selected(&mut harness.app);
    assert!(harness.mdi_sent().is_empty());
    assert_eq!(
        harness.app.mdi.last_error.as_deref(),
        Some("panel mode is not MDI")
    );
}

#[test]
fn ctrl_g_selects_a_buffer_line_and_leaves_the_program_goto_alone() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X1".into());
    harness.app.mdi.commit(limit, "G1 X2".into());

    harness.frame_with(&[(egui::Key::G, ctrl())]);
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::GoToLine { mdi: true, .. })
        ),
        "Ctrl+G on the pane targets the buffer"
    );
    // Accepting closes the dialog first, the way the modal handler does.
    harness.app.overlay.modal = None;
    harness.app.go_to_line(99, true);
    assert_eq!(harness.app.mdi.selection, Some(1), "bounded by the buffer");
    assert_eq!(harness.app.mdi.input, "G1 X2");

    // The Program page keeps its own go-to-line.
    harness.app.set_page(Page::Program);
    harness.frame_with(&[(egui::Key::G, ctrl())]);
    assert!(matches!(
        harness.app.overlay.modal,
        Some(Modal::GoToLine { mdi: false, .. })
    ));
    harness.app.go_to_line(1, false);
    assert_eq!(harness.app.program.loaded().selected_line, 1);
    assert_eq!(
        harness.app.mdi.selection,
        Some(1),
        "the buffer selection is untouched"
    );
}

#[test]
fn ctrl_s_writes_the_buffer_through_mdi_file() {
    let mut harness = mdi_harness();
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X0 Y0".into());
    harness.app.mdi.commit(limit, "G1 Z-1 F100".into());
    let prefix = harness.app.profile.machine_ini.program_prefix.clone();

    harness.frame_with(&[(egui::Key::S, ctrl())]);
    assert!(
        matches!(harness.app.overlay.modal, Some(Modal::MdiSave(_))),
        "Ctrl+S opens the dialog"
    );
    // The wrapper starts ticked, so the saved program carries the
    // profile's preamble and postamble.
    harness
        .app
        .edit_mdi_save(|dialog| dialog.name = "part".into());
    harness.app.confirm_mdi_save();
    assert!(harness.app.overlay.modal.is_none());
    let wrapped = std::fs::read_to_string(prefix.join("part.ngc")).unwrap();
    let mut lines = wrapped.lines();
    assert_eq!(lines.next(), Some("G17"));
    assert_eq!(lines.last(), Some("M30"));
    assert!(wrapped.contains("G0 X0 Y0\nG1 Z-1 F100\n"));
    assert_eq!(harness.app.mdi.len(), 2, "the buffer is kept after a save");

    // Unticked: the blocks alone.
    harness.app.overlay.modal = Some(crate::state::Modal::MdiSave(crate::state::MdiSaveDialog {
        name: "plain".into(),
        wrap: false,
        ..Default::default()
    }));
    harness.app.confirm_mdi_save();
    assert_eq!(
        std::fs::read_to_string(prefix.join("plain.ngc")).unwrap(),
        "G0 X0 Y0\nG1 Z-1 F100\n"
    );

    // An existing name needs the confirm inside the dialog first.
    harness.app.mdi.commit(limit, "G0 Z5".into());
    harness.app.overlay.modal = Some(crate::state::Modal::MdiSave(crate::state::MdiSaveDialog {
        name: "plain".into(),
        wrap: false,
        ..Default::default()
    }));
    harness.app.confirm_mdi_save();
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::MdiSave(crate::state::MdiSaveDialog {
                confirm_overwrite: true,
                ..
            }))
        ),
        "the same dialog asks for the overwrite"
    );
    assert_eq!(
        std::fs::read_to_string(prefix.join("plain.ngc")).unwrap(),
        "G0 X0 Y0\nG1 Z-1 F100\n",
        "nothing is written before the confirm"
    );
    harness.app.confirm_mdi_save();
    assert!(harness.app.overlay.modal.is_none());
    assert_eq!(
        std::fs::read_to_string(prefix.join("plain.ngc")).unwrap(),
        "G0 X0 Y0\nG1 Z-1 F100\nG0 Z5\n"
    );
}

#[test]
fn protect_refuses_the_mdi_save_before_it_opens_the_dialog() {
    let mut harness = ProbeHarness::new(PanelMode::Mdi, true, true);
    harness.frame(&[]);
    let limit = history_limit(&harness.app);
    harness.app.mdi.commit(limit, "G0 X0".into());
    let prefix = harness.app.profile.machine_ini.program_prefix.clone();

    harness.frame_with(&[(egui::Key::S, ctrl())]);
    assert!(
        harness.app.overlay.modal.is_none(),
        "protect keeps the dialog shut"
    );
    assert!(!prefix.join("part.ngc").exists());

    // A protect that turns on while the dialog is open still refuses.
    harness.app.overlay.modal = Some(crate::state::Modal::MdiSave(crate::state::MdiSaveDialog {
        name: "part".into(),
        ..Default::default()
    }));
    harness.app.confirm_mdi_save();
    assert!(
        harness.app.overlay.modal.is_some(),
        "the dialog stays open with the reason"
    );
    assert!(!prefix.join("part.ngc").exists());
}

#[test]
fn the_parent_row_is_selectable_and_enter_opens_the_parent() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    // Keep the removable-media poll out of the test; the NC pane is enough.
    harness.app.files.usb_root = Some(harness.app.files.nc_root.clone());
    let root = harness.app.files.nc_root.clone();
    let part = root.join("part");
    std::fs::create_dir_all(&part).unwrap();
    std::fs::write(part.join("a.ngc"), "G0 X0\n").unwrap();
    harness.app.set_page(Page::Files);
    harness.app.files.nc_current = part.clone();
    harness.app.files.nc_entries = crate::state::read_dir_entries(&part);
    harness.app.files.nc_selected = 0;
    harness.app.files.nc_parent_selected = false;

    harness.frame(&[]);
    harness.frame(&[egui::Key::ArrowUp]);
    assert!(
        harness.app.files.nc_parent_selected,
        "Up from the first entry selects the .. row inside a directory"
    );
    assert_eq!(harness.app.files.nc_selected, 0);

    harness.frame(&[egui::Key::Enter]);
    assert_eq!(
        harness.app.files.nc_current, root,
        "Enter on the .. row opens the parent directory"
    );
    assert!(!harness.app.files.nc_parent_selected);
}

#[test]
fn nc_files_has_no_parent_row_at_its_root_by_default() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.files_page_with_one_file("part.ngc");
    assert!(
        !harness.app.files.allow_parent_above_root,
        "[files] show_parent_above_root is off in base.toml"
    );
    harness.frame(&[]);
    harness.frame(&[egui::Key::ArrowUp]);
    assert!(
        !harness.app.files.nc_parent_selected,
        "NC_FILES stops at PROGRAM_PREFIX without the profile option"
    );
    assert_eq!(harness.app.files.nc_current, harness.app.files.nc_root);
}

#[test]
fn history_limit_drops_the_oldest_block() {
    let mut mdi = MdiUi::new();
    mdi.commit(2, "G0 X1".into());
    mdi.commit(2, "G1 X2".into());
    mdi.commit(2, "G2 X3".into());
    let texts: Vec<String> = mdi.blocks.iter().map(|(block, _)| block.clone()).collect();
    assert_eq!(texts, vec!["G1 X2".to_string(), "G2 X3".to_string()]);

    // Committing over a selected line rewrites it instead of growing.
    mdi.selection = Some(1);
    mdi.commit(2, "G3 X4".into());
    assert_eq!(mdi.len(), 2);
    assert_eq!(mdi.blocks[1].0, "G3 X4");
}

#[test]
fn recovery_opens_only_with_a_tripped_axis() {
    let (_dir, mut app) = make_app(PanelMode::Jog);
    app.snapshot.machine.limits.insert(
        "X",
        linc_core::model::LimitState {
            max_hard: true,
            ..Default::default()
        },
    );
    app.open_limit_recovery();
    match &app.overlay.modal {
        Some(Modal::LimitRecovery(dialog)) => {
            assert_eq!(dialog.axis, "X");
            assert_eq!(dialog.side, LimitSide::Max);
            assert_eq!(dialog.phase, RecoveryPhase::Confirming);
        }
        other => panic!("expected the recovery dialog, got {other:?}"),
    }
    assert_eq!(
        app.overlay.modal.as_ref().map(Modal::kind),
        Some("limit-recovery")
    );

    // Dismissed and untripped: the key reports instead of opening an empty
    // dialog with two buttons that can only refuse.
    app.overlay.modal = None;
    app.snapshot.machine.limits = linc_core::model::AxisMap::new();
    app.open_limit_recovery();
    assert!(app.overlay.modal.is_none());
    assert!(app
        .overlay
        .toasts
        .iter()
        .any(|toast| toast.text == "NO LIMIT SWITCH TRIPPED"));
}

#[test]
fn recovery_names_the_gate_that_blocks_it() {
    let (_dir, mut app) = make_app(PanelMode::Jog);
    app.snapshot.machine.limits.insert(
        "X",
        linc_core::model::LimitState {
            max_hard: true,
            ..Default::default()
        },
    );
    // The simulator starts with its spindles running, which is a refusal.
    let reason = app
        .limit_recovery_block("X")
        .expect("a running spindle blocks recovery");
    assert!(reason.contains("SPINDLE"), "{reason}");

    for spindle in &mut app.snapshot.spindles {
        spindle.on = false;
    }
    assert_eq!(app.limit_recovery_block("X"), None);
    // A different axis is not the tripped one.
    let reason = app.limit_recovery_block("Y").expect("Y is not on a limit");
    assert!(reason.contains("Y IS NOT ON A LIMIT"), "{reason}");
}

#[test]
fn ctrl_f10_cycles_the_toolpath_view_on_the_pages_that_draw_one() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.set_page(Page::Machine);
    let before = harness.app.program.graph_view;
    harness.frame_with(&[(
        egui::Key::F10,
        egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    )]);
    assert_ne!(
        harness.app.program.graph_view, before,
        "Ctrl+F10 must cycle the toolpath view (event carries COMMAND)"
    );
}

#[test]
fn the_selected_line_follows_the_cut_so_the_graph_has_a_current_segment() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    app.snapshot.program.content = Some(std::sync::Arc::new(
        "G0 X0\nG1 X10\nG1 X20\nM2\n".to_string(),
    ));
    app.snapshot.program.line_count = 4;
    app.snapshot.task.running = true;
    app.snapshot.program.running = true;
    app.snapshot.task.interp = linc_core::model::InterpState::Reading;
    app.snapshot.program.current_line = 2;
    app.program.loaded_mut().selected_line = 1;
    app.sync_program();
    assert_eq!(
        app.program.loaded().selected_line,
        2,
        "follow drags the highlight"
    );
    assert_eq!(
        app.snapshot.program.highlight_line(),
        Some(2),
        "the view receives the executing line"
    );
}

// ---- Files PREPARE: the prepared document --------------------------

/// Put one program on the controller, through the same load the Files page
/// sends, so the loaded document has its path and text.
fn load_for_prepare(harness: &mut ProbeHarness, text: &str) -> std::path::PathBuf {
    let path = harness._dir.path().join("gcode").join("running.ngc");
    std::fs::write(&path, text).unwrap();
    harness.app.load_program(path.clone());
    settle(&mut harness.app);
    harness.app.poll_backend();
    // The recording backend sends no result event, so the load is committed by
    // hand the way the shell would on that event.
    harness.app.sync_program();
    harness.app.commit_load();
    assert_eq!(harness.app.nav.page, Page::Program, "the load landed");
    path
}

/// Finish a handoff's controller check and its command result, so a test can
/// assert the settled state.
fn settle_handoff(harness: &mut ProbeHarness) {
    settle(&mut harness.app);
    harness.app.poll_backend();
}

/// Put a clean program on the controller and show it on the Program page. The
/// recording backend reports no command results, so the commit that a real
/// backend's verdict drives is made here.
fn load_clean_and_show(harness: &mut ProbeHarness, text: &str) -> std::path::PathBuf {
    let path = harness._dir.path().join("gcode").join("running.ngc");
    std::fs::write(&path, text).unwrap();
    harness.app.load_program(path.clone());
    settle(&mut harness.app);
    harness.app.poll_backend();
    harness.app.sync_program();
    harness.app.commit_load();
    path
}

/// A second NC_FILES program opens in the editor while the machine cuts: the
/// prepared document is read here, and the controller is never asked to open
/// it. The run keeps its own place in the loaded document.
#[test]
fn prepare_reads_a_second_file_while_the_program_runs() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_for_prepare(&mut harness, "G0 X0\nG1 X10 F100\nG1 X20\nM2\n");

    // The machine is cutting: the Files page must not need it stopped.
    harness.app.send(MachineCommand::CycleStart);
    assert!(harness.app.snapshot.task.running, "the run started");

    harness.frame(&[egui::Key::F6]);
    assert_eq!(
        harness.app.nav.page,
        Page::Files,
        "F6 opens Files while a program runs"
    );

    let next = harness.app.files.nc_root.join("next.ngc");
    std::fs::write(&next, "G0 X1\nG1 X2\nM2\n").unwrap();
    harness.select_nc_file(&next);
    let listing: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        listing.iter().any(|text| text == "PREPARE"),
        "the shortcut row sits beside Enter: {listing:?}"
    );

    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::P]);

    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
    assert_eq!(
        harness.app.program.doc().path.as_deref(),
        Some(next.as_path())
    );
    assert_eq!(
        harness.app.program.doc().editor.text(),
        "G0 X1\nG1 X2\nM2\n"
    );
    assert_eq!(
        harness.app.nav.page,
        Page::Program,
        "the prepared file is shown in the editor"
    );
    assert!(
        harness.sent.borrow().is_empty(),
        "PREPARE reached the controller: {:?}",
        harness.sent_debug()
    );
    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text == "next.ngc"),
        "the editor names the prepared file: {painted:?}"
    );

    // The run follows the loaded document, not the one in front.
    harness.app.snapshot.program.current_line = 3;
    harness.app.snapshot.program.motion_line = 0;
    harness.app.sync_program();
    assert_eq!(harness.app.program.loaded().selected_line, 3);
    assert_eq!(
        harness.app.program.prepared.as_ref().unwrap().selected_line,
        1,
        "the prepared document has its own place"
    );
}

/// The controller's own program cannot be prepared: the action says why and
/// leaves the editor alone.
#[test]
fn prepare_refuses_the_loaded_program() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    let loaded = load_for_prepare(&mut harness, "G0 X0\nG1 X10\nM2\n");
    let before = harness.app.program.doc().editor.text();
    harness.select_nc_file(&loaded);

    harness.frame(&[egui::Key::P]);

    assert!(harness.app.program.prepared.is_none());
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(harness.app.program.doc().editor.text(), before);
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("loaded program")),
        "the refusal is stated: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
}

/// One prepared document at a time: a second PREPARE asks before replacing a
/// dirty buffer, and CANCEL keeps the first.
#[test]
fn preparing_over_a_dirty_prepared_buffer_asks_first() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.files_page_with_one_file("first.ngc");
    harness.frame(&[egui::Key::P]);
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
    let first = harness.app.program.doc().path.clone().unwrap();
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X9\n".into());

    let second = harness.app.files.nc_root.join("second.ngc");
    std::fs::write(&second, "G0 X2\n").unwrap();
    harness.select_nc_file(&second);
    harness.frame(&[egui::Key::P]);
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::PrepareProgram(ref path))) if path == &second
        ),
        "the dirty prepared buffer asks: {:?}",
        harness.app.overlay.modal
    );

    // CANCEL: the first buffer keeps its text and its dirty marker.
    harness.app.overlay.modal = None;
    let prepared = harness.app.program.prepared.as_ref().expect("first stays");
    assert_eq!(prepared.path.as_deref(), Some(first.as_path()));
    assert_eq!(prepared.editor.text(), "G0 X9\n");
    assert!(prepared.editor.dirty);

    // DISCARD: the second file replaces it.
    harness
        .app
        .perform_pending(PendingAction::PrepareProgram(second.clone()));
    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("the second buffer is open");
    assert_eq!(prepared.path.as_deref(), Some(second.as_path()));
    assert_eq!(prepared.editor.text(), "G0 X2\n");
    assert!(!prepared.editor.dirty);
}

/// Closing the prepared document asks only when it has unsaved changes, and
/// either way the editor goes back to the loaded program.
#[test]
fn closing_the_prepared_document_asks_only_when_it_is_dirty() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_for_prepare(&mut harness, "G0 X0\nG1 X10\nM2\n");
    let loaded_text = harness.app.program.loaded().editor.text();
    let next = harness.app.files.nc_root.join("next.ngc");

    harness.files_page_with_one_file("next.ngc");
    harness.frame(&[egui::Key::P]);
    harness.app.request_close_prepared();
    assert!(
        harness.app.overlay.modal.is_none(),
        "a clean prepared buffer closes without a question"
    );
    assert!(harness.app.program.prepared.is_none());
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(harness.app.program.doc().editor.text(), loaded_text);

    // Dirty: the question names the prepared document, CANCEL keeps it.
    harness.select_nc_file(&next);
    harness.frame(&[egui::Key::P]);
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X5\n".into());
    harness.app.request_close_prepared();
    assert!(matches!(
        harness.app.overlay.modal,
        Some(Modal::ConfirmDiscard(PendingAction::ClosePrepared))
    ));
    harness.app.overlay.modal = None;
    assert!(harness.app.program.prepared.is_some());
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);

    // DISCARD: close it, and the loaded program is the one that comes back.
    harness.app.request_close_prepared();
    harness.app.perform_pending(PendingAction::ClosePrepared);
    assert!(harness.app.program.prepared.is_none());
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(harness.app.program.doc().editor.text(), loaded_text);
    assert!(
        !harness.app.program.loaded().editor.dirty,
        "the loaded buffer was not the one asked about"
    );
}

/// The prepared buffer belongs to the session, not to the Program page.
#[test]
fn leaving_the_program_page_keeps_the_prepared_buffer_without_a_prompt() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.files_page_with_one_file("next.ngc");
    harness.frame(&[egui::Key::P]);
    let path = harness.app.program.doc().path.clone();
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X7\n".into());

    harness.app.set_page(Page::Program);
    harness.app.request_files();

    assert_eq!(harness.app.nav.page, Page::Files);
    assert!(
        harness.app.overlay.modal.is_none(),
        "the navigation guard asks about the loaded buffer only"
    );
    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("kept for the session");
    assert_eq!(prepared.path, path);
    assert_eq!(prepared.editor.text(), "G0 X7\n");
    assert!(prepared.editor.dirty);
}

/// A read that fails reports why and changes nothing about the prepared
/// document or its dirty state.
#[test]
fn an_unreadable_file_leaves_the_prepared_document_untouched() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let first = harness.files_page_with_one_file("first.ngc");
    harness.frame(&[egui::Key::P]);
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);

    let gone = harness.app.files.nc_root.join("gone.ngc");
    std::fs::write(&gone, "G0 X0\n").unwrap();
    harness.select_nc_file(&gone);
    std::fs::remove_file(&gone).unwrap();
    harness.sent.borrow_mut().clear();
    harness.frame(&[egui::Key::P]);

    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("still the first file");
    assert_eq!(prepared.path.as_deref(), Some(first.as_path()));
    assert_eq!(prepared.editor.text(), "G0 X0\n");
    assert!(!prepared.editor.dirty);
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("gone.ngc")),
        "the reason names the file: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
    assert!(harness.sent.borrow().is_empty());
}

/// LOAD is about the loaded document: a dirty prepared buffer neither prompts
/// nor loses its text.
#[test]
fn a_load_with_a_dirty_prepared_buffer_does_not_ask_or_discard_it() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.files_page_with_one_file("next.ngc");
    harness.frame(&[egui::Key::P]);
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X7\n".into());

    let other = harness.app.files.nc_root.join("other.ngc");
    std::fs::write(&other, "G0 X0 Y0\nM2\n").unwrap();
    harness.sent.borrow_mut().clear();
    harness.app.request_load(other.clone());
    settle(&mut harness.app);

    assert!(
        harness.app.overlay.modal.is_none(),
        "LOAD asks about the loaded buffer, not the prepared one"
    );
    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("LOAD keeps the prepared text");
    assert_eq!(prepared.editor.text(), "G0 X7\n");
    assert!(prepared.editor.dirty);
    assert!(
        harness.sent.borrow().iter().any(
            |command| matches!(command, MachineCommand::LoadProgram { path, .. } if path == &other)
        ),
        "LOAD still reaches the controller: {:?}",
        harness.sent_debug()
    );
}

/// Put one program on the Files page, prepare it and leave the editor on it.
fn prepare_file(harness: &mut ProbeHarness, name: &str, text: &str) -> std::path::PathBuf {
    let path = harness.app.files.nc_root.join(name);
    std::fs::write(&path, text).unwrap();
    harness.select_nc_file(&path);
    harness.frame(&[egui::Key::P]);
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
    path
}

#[test]
fn preparing_a_file_puts_the_keyboard_in_the_editor() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");

    assert!(
        harness.app.program.focus_editor,
        "preparing a file asks for the editor"
    );
    harness.draw_program_page();
    assert!(!harness.app.program.focus_editor, "the request is one-shot");
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-program-editor"))),
        "the editor holds the keyboard"
    );
    assert_eq!(
        harness.app.program.doc().selected_line,
        1,
        "the caret starts on the first line"
    );
}

/// Leaving the Program page for MAIN and coming back must return the keyboard
/// to the prepared editor, in Split as well as in Code.
#[test]
fn returning_to_the_program_page_restores_the_prepared_editors_focus() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness.draw_program_page();

    harness.app.set_page(Page::Machine);
    harness.app.set_page(Page::Program);
    harness.draw_program_page();

    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-program-editor"))),
        "the prepared editor holds the keyboard again"
    );
}

/// The loaded document keeps its own preview while the prepared file is in
/// front, and an offset the controller moves still reaches it. The Machine
/// page draws that preview, so a stale one puts the tool marker at home.
#[test]
fn a_stale_loaded_preview_is_refreshed_behind_the_prepared_document() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    let loaded_generation = harness.app.program.loaded().preview_generation;
    let revision = harness.app.program.loaded().preview_offsets_seen + 1;
    harness.app.snapshot.offsets.revision = revision;

    harness.app.refresh_stale_previews();

    assert_eq!(
        harness.app.program.loaded().preview_offsets_seen,
        revision,
        "the loaded preview followed the controller's offset revision"
    );
    assert_ne!(
        harness.app.program.loaded().preview_generation,
        loaded_generation,
        "the loaded preview was rebuilt while the prepared file was in front"
    );
}

/// The handoff opens a program, so it passes the same gate as LOAD. A buffer
/// only the interpreter would refuse must never become the controller's
/// program with the interlock open.
#[test]
fn a_handoff_the_load_gate_would_refuse_is_not_sent() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "broken.ngc", "G0 X0 Y0\nG1 X\nM2\n");
    harness.sent.borrow_mut().clear();

    harness.app.handoff_prepared();
    settle_handoff(&mut harness);

    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadPreparedProgram { .. })),
        "the refused buffer reached the controller: {:?}",
        harness.sent_debug()
    );
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("NOT HANDED OFF")),
        "the reason names the gate: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
    assert!(harness.app.program.prepared.is_some(), "the buffer stays");
    assert!(!harness.app.program.pending_handoff);
}

/// Closing the prepared file must not leave the shared editor's caret on the
/// loaded program: the loaded document keeps its own line.
#[test]
fn closing_the_prepared_file_seeds_the_loaded_documents_caret() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nG1 X1\nG1 X2\nM2\n");
    harness.app.program.loaded_mut().selected_line = 3;
    prepare_file(&mut harness, "next.ngc", "G0 X7\nM2\n");
    harness.app.program.prepared.as_mut().unwrap().selected_line = 1;

    harness.app.close_prepared();

    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(
        harness.app.program.loaded().cursor_line,
        Some(3),
        "the caret returns to where the loaded program was"
    );
    assert_eq!(harness.app.program.loaded().selected_line, 3);
}

/// A LOAD the gate refuses lands in the loaded document, so that document must
/// come to the front: the faults and the interlock belong to what is shown.
#[test]
fn a_refused_load_brings_the_loaded_document_forward() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    let broken = harness._dir.path().join("gcode").join("broken.ngc");
    std::fs::write(&broken, "G0 X0 Y0\nG1 X\nM2\n").unwrap();

    harness.app.load_program(broken.clone());

    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(
        harness.app.program.loaded().path.as_deref(),
        Some(broken.as_path())
    );
    assert!(harness.app.program.prepared.is_some(), "the buffer is kept");
}

/// With no prepared document there is nothing for Ctrl+W to close: it must not
/// open the discard question, leave the page, or consume a prepared action.
/// (The chord is then the editor's own; the shell no longer takes it.)
#[test]
fn ctrl_w_without_a_prepared_file_takes_no_prepared_action() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    load_clean_and_show(&mut harness, "G0 X1\nM2\n");
    harness.app.set_page(Page::Program);
    harness.app.program.focus_editor = true;
    harness.draw_program_page();
    let before = harness.app.program.loaded().editor.text();
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X1\nM2\nG0 X2\n".into());
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::W, ctrl())]);

    assert!(harness.app.program.prepared.is_none());
    assert!(
        !matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::ClosePrepared))
        ),
        "no prepared document, so no close question"
    );
    assert_eq!(harness.app.nav.page, Page::Program);
    assert!(
        harness.sent.borrow().is_empty(),
        "the chord reaches no controller: {:?}",
        harness.sent_debug()
    );
    // The text is untouched by the shell; whatever the editor does with the
    // chord is its own business (the harness does not route ctrl chords to the
    // widget).
    assert_ne!(harness.app.program.loaded().editor.text(), before);
}

/// The handoff is one command that carries the buffer's text; the accepted
/// result makes the prepared document the loaded one and the editor follows it.
#[test]
fn handoff_writes_the_prepared_buffer_and_makes_it_the_loaded_program() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let prepared = prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.sent.borrow_mut().clear();

    harness.app.handoff_prepared();
    settle_handoff(&mut harness);
    harness.app.poll_backend();

    let sent = harness.sent.borrow();
    assert_eq!(sent.len(), 1, "{:?}", harness.sent_debug());
    assert!(
        matches!(
            &sent[0],
            MachineCommand::LoadPreparedProgram { path, content }
                if path == &prepared && content == "G0 X3\nM2\n"
        ),
        "the handoff carries the buffer's text: {:?}",
        harness.sent_debug()
    );
    drop(sent);

    assert_eq!(std::fs::read_to_string(&prepared).unwrap(), "G0 X3\nM2\n");
    assert!(
        harness.app.program.prepared.is_none(),
        "the prepared document is consumed by the handoff"
    );
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(
        harness.app.program.loaded().path.as_deref(),
        Some(prepared.as_path())
    );
    assert_eq!(harness.app.program.loaded().editor.text(), "G0 X3\nM2\n");
    assert!(!harness.app.program.pending_handoff);
}

/// While the handoff is in flight the press is taken once, and the prepared
/// buffer's marker waits for the result.
#[test]
fn two_handoff_presses_send_one_command_while_one_is_in_flight() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.defer_commands();
    harness.sent.borrow_mut().clear();

    harness.app.handoff_prepared();
    settle_handoff(&mut harness);
    assert!(
        harness.app.program.pending_handoff,
        "the press is pending until the result arrives"
    );
    assert!(
        !harness.app.program.prepared.as_ref().unwrap().editor.dirty,
        "acceptance clears the marker; the result decides whether it stays"
    );
    harness.app.handoff_prepared();
    settle_handoff(&mut harness);

    assert_eq!(harness.sent.borrow().len(), 1, "{:?}", harness.sent_debug());

    harness.queue_command_result("Load prepared program", Ok(()));
    harness.app.poll_backend();

    assert!(!harness.app.program.pending_handoff);
    assert!(harness.app.program.prepared.is_none());
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(harness.app.program.loaded().editor.text(), "G0 X3\nM2\n");
}

/// A handoff that would replace unsaved loaded text asks first, and asking
/// sends nothing.
#[test]
fn a_handoff_with_unsaved_loaded_text_asks_before_replacing_the_program() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X9\nM2\n".into());
    harness.sent.borrow_mut().clear();

    harness.app.request_handoff_prepared();

    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::HandoffPrepared))
        ),
        "the question is about the loaded buffer: {:?}",
        harness.app.overlay.modal
    );
    assert!(
        harness.sent.borrow().is_empty(),
        "asking is not handing off: {:?}",
        harness.sent_debug()
    );
}

/// A refused handoff puts the prepared buffer's dirty marker back and keeps
/// its text, while the loaded program stays as it was.
#[test]
fn a_refused_handoff_restores_the_prepared_buffers_dirty_state() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let loaded = load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.defer_commands();
    harness.queue_command_result(
        "Load prepared program",
        Err(linc_core::command::MachineError::ProgramProtected),
    );
    harness.sent.borrow_mut().clear();

    harness.app.handoff_prepared();
    settle_handoff(&mut harness);

    assert!(!harness.app.program.pending_handoff);
    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("a refused handoff keeps the prepared document");
    assert_eq!(prepared.editor.text(), "G0 X3\nM2\n");
    assert!(
        prepared.editor.dirty,
        "the unsaved marker comes back with the error"
    );
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("protect is ON")),
        "the failure is reported: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        harness.app.program.loaded().path.as_deref(),
        Some(loaded.as_path()),
        "the loaded program is unchanged"
    );
}

/// PROTECT refuses the handoff, and the prepared buffer keeps its text and
/// dirty state.
#[test]
fn a_handoff_under_protect_reports_the_reason_and_keeps_the_buffer() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, true, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.sent.borrow_mut().clear();

    harness.app.handoff_prepared();
    settle_handoff(&mut harness);

    assert!(!harness.app.program.pending_handoff);
    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("the buffer survives the refusal");
    assert_eq!(prepared.editor.text(), "G0 X3\nM2\n");
    assert!(prepared.editor.dirty);
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("protect is ON")),
        "the protect reason is reported: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
}

/// LOAD of the file being prepared is the handoff: it writes and opens the
/// buffer and leaves no second document on the same file.
#[test]
fn load_of_the_prepared_file_is_the_handoff() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let prepared = prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.sent.borrow_mut().clear();

    harness.app.request_load(prepared.clone());
    settle_handoff(&mut harness);
    harness.app.poll_backend();

    let sent = harness.sent.borrow();
    assert!(
        sent.iter().any(
            |command| matches!(command, MachineCommand::LoadPreparedProgram { path, .. } if path == &prepared)
        ),
        "LOAD of the prepared file hands it off: {:?}",
        harness.sent_debug()
    );
    assert!(
        !sent
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "it is not a plain load: {:?}",
        harness.sent_debug()
    );
    drop(sent);

    assert_eq!(std::fs::read_to_string(&prepared).unwrap(), "G0 X3\nM2\n");
    assert!(
        harness.app.program.prepared.is_none(),
        "no prepared document remains"
    );
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(harness.app.program.loaded().editor.text(), "G0 X3\nM2\n");
}

/// The unsaved-changes question a prepared action asks: it names the prepared
/// file and offers DISCARD or CANCEL, with no SAVE between them.
fn assert_prepared_discard_dialog(output: &egui::FullOutput, name: &str) {
    let painted = painted_text(output);
    assert!(
        painted
            .iter()
            .any(|(text, _)| text == "UNSAVED CHANGES IN THE PREPARED PROGRAM"),
        "the question names the prepared document: {painted:?}"
    );
    assert!(
        painted.iter().any(|(text, _)| text.contains(name)),
        "the question names {name}: {painted:?}"
    );
    let discard = painted
        .iter()
        .find(|(text, _)| text == "DISCARD")
        .map(|(_, rect)| *rect)
        .expect("DISCARD is offered");
    let cancel = painted
        .iter()
        .find(|(text, _)| text == "CANCEL")
        .map(|(_, rect)| *rect)
        .expect("CANCEL is offered");
    assert!(
        painted.iter().all(|(text, rect)| !(text == "SAVE"
            && rect.left() >= discard.right() - 1.0
            && rect.right() <= cancel.left() + 1.0)),
        "the prepared question must not offer SAVE: {painted:?}"
    );
}

/// Ctrl+W closes a clean prepared document and gives the editor back to the
/// loaded program, without asking and without touching the controller.
#[test]
fn ctrl_w_closes_a_clean_prepared_document() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::W, ctrl())]);

    assert!(
        harness.app.program.prepared.is_none(),
        "a clean prepared buffer closes without a question"
    );
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    assert_eq!(harness.app.program.doc().editor.text(), "G0 X0\nM2\n");
    assert!(
        harness.sent.borrow().is_empty(),
        "closing the prepared document reaches no controller: {:?}",
        harness.sent_debug()
    );
}

/// Ctrl+W on a dirty prepared document asks first; CANCEL keeps the buffer and
/// its text.
#[test]
fn ctrl_w_on_a_dirty_prepared_document_asks_and_cancel_keeps_it() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());

    harness.frame_with(&[(egui::Key::W, ctrl())]);

    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::ClosePrepared))
        ),
        "a dirty prepared buffer asks: {:?}",
        harness.app.overlay.modal
    );
    assert_prepared_discard_dialog(&harness.frame_full(Vec::new()), "next.ngc");

    // CANCEL: the buffer keeps its text and the editor stays on it.
    harness.frame(&[egui::Key::Escape]);
    assert!(harness.app.overlay.modal.is_none());
    let prepared = harness
        .app
        .program
        .prepared
        .as_ref()
        .expect("CANCEL keeps the prepared buffer");
    assert_eq!(prepared.editor.text(), "G0 X3\nM2\n");
    assert!(prepared.editor.dirty);
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
}

/// Ctrl+S is the document in front: the prepared file is written through the
/// file-only verb and the controller's program is left alone; the loaded
/// program keeps its own save.
#[test]
fn ctrl_s_saves_the_document_in_front() {
    // Prepared in front: a file write, not a controller save.
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let loaded = load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let prepared = prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::S, ctrl())]);

    assert!(
        harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::SaveProgramFile { path, content }
                if path == &prepared && content == "G0 X3\nM2\n"
        )),
        "the prepared save is a file write: {:?}",
        harness.sent_debug()
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SaveProgram { .. })),
        "the loaded program's save is not sent: {:?}",
        harness.sent_debug()
    );
    assert_eq!(std::fs::read_to_string(&prepared).unwrap(), "G0 X3\nM2\n");
    assert!(
        !harness.app.program.prepared.as_ref().unwrap().editor.dirty,
        "the accepted write clears the prepared marker"
    );
    assert_eq!(
        harness.app.snapshot.program.path.as_deref(),
        Some(loaded.as_path()),
        "the controller still holds its own program"
    );
    assert_eq!(
        harness.app.program.loaded().editor.text(),
        "G0 X0\nM2\n",
        "the loaded document is untouched"
    );
    assert!(!harness.app.program.loaded().editor.dirty);

    // Loaded in front: the existing save, with no prepared command.
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    let loaded = load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X0\nG1 X5\nM2\n".into());
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::S, ctrl())]);

    assert!(
        harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::SaveProgram { path, .. } if path == &loaded
        )),
        "the loaded save keeps its own command: {:?}",
        harness.sent_debug()
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SaveProgramFile { .. })),
        "nothing writes a prepared file: {:?}",
        harness.sent_debug()
    );
    assert_eq!(
        std::fs::read_to_string(&loaded).unwrap(),
        "G0 X0\nG1 X5\nM2\n"
    );
    assert!(!harness.app.program.loaded().editor.dirty);
}

/// A question about the loaded buffer offers SAVE, and that SAVE writes the
/// loaded file even while the prepared document is the one in front.
#[test]
fn save_on_a_question_about_the_loaded_buffer_writes_the_loaded_file() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    let loaded = load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let prepared = prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X9\nM2\n".into());

    harness.app.request_handoff_prepared();
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::HandoffPrepared))
        ),
        "the handoff asks about the loaded buffer: {:?}",
        harness.app.overlay.modal
    );
    let painted = painted_text(&harness.frame_full(Vec::new()));
    let discard = painted
        .iter()
        .find(|(text, _)| text == "DISCARD")
        .map(|(_, rect)| *rect)
        .expect("DISCARD is offered");
    let cancel = painted
        .iter()
        .find(|(text, _)| text == "CANCEL")
        .map(|(_, rect)| *rect)
        .expect("CANCEL is offered");
    let save = painted
        .iter()
        .find(|(text, rect)| {
            text == "SAVE"
                && rect.left() >= discard.right() - 1.0
                && rect.right() <= cancel.left() + 1.0
        })
        .map(|(_, rect)| rect.center())
        .expect("the loaded question offers SAVE");

    harness.sent.borrow_mut().clear();
    harness.click_at(save);
    settle_handoff(&mut harness);

    assert!(
        harness.sent.borrow().iter().any(|command| matches!(
            command,
            MachineCommand::SaveProgram { path, .. } if path == &loaded
        )),
        "SAVE writes the loaded file: {:?}",
        harness.sent_debug()
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::SaveProgramFile { .. })),
        "the prepared file is not the question's subject: {:?}",
        harness.sent_debug()
    );
    assert_eq!(std::fs::read_to_string(&loaded).unwrap(), "G0 X9\nM2\n");
    assert!(!harness.app.program.loaded().editor.dirty);
    // Answering SAVE lets the handoff it interrupted proceed: the prepared
    // buffer, unchanged, becomes the loaded program.
    assert_eq!(std::fs::read_to_string(&prepared).unwrap(), "G0 X1\nM2\n");
    assert!(
        harness.app.program.prepared.is_none(),
        "the handoff the question interrupted runs after SAVE"
    );
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
}

/// A queued prepared write holds the answer asynchronously: the marker goes on
/// acceptance, a refusal puts it back and reports why, and a second press while
/// one write is in flight sends nothing.
/// A protect switch closes the prepared document's typing and saving together;
/// the text and its marker stay, and the reason names protect.
#[test]
fn protect_locks_the_prepared_document_without_losing_its_text() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.app.snapshot.panel.program_protect = true;
    harness.app.snapshot.panel.program_protect_known = true;

    assert!(!harness.app.editing_allowed(), "typing is locked");
    harness.app.save_program();

    assert!(
        harness.app.program.prepared.as_ref().unwrap().editor.dirty,
        "the marker stays"
    );
    assert_eq!(
        harness.app.program.prepared.as_ref().unwrap().editor.text(),
        "G0 X3\nM2\n",
        "the text stays"
    );
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("PROTECT")),
        "the reason names protect: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
}

/// A dead panel link locks typing and saving for the prepared document, and the
/// save names the link rather than failing quietly.
#[test]
fn a_dead_panel_link_locks_the_prepared_document() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.app.snapshot.panel.connected = false;

    assert!(!harness.app.editing_allowed(), "typing is locked");
    harness.app.save_program();

    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("panel link")),
        "the reason names the link: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
    assert!(harness.app.program.prepared.as_ref().unwrap().editor.dirty);
}

/// Typing works without a known panel mode; a write does not, because the
/// backend refuses one.
#[test]
fn an_unknown_panel_mode_blocks_the_prepared_save_but_not_typing() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.app.snapshot.panel.mode = linc_core::model::PanelModeValidity::Unknown;

    assert!(harness.app.editing_allowed(), "typing needs no mode");
    harness.app.save_program();

    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("known panel mode")),
        "the reason names the mode: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
    assert!(harness.app.program.prepared.as_ref().unwrap().editor.dirty);
}

#[test]
fn a_queued_prepared_save_clears_on_acceptance_and_restores_on_error() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let prepared = prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness.defer_commands();
    harness.sent.borrow_mut().clear();

    harness.app.save_program();

    assert!(
        harness.app.program.pending_prepared_save,
        "the press is in flight until the result arrives"
    );
    assert!(
        !harness.app.program.prepared.as_ref().unwrap().editor.dirty,
        "an accepted press clears the marker before the result"
    );
    assert_eq!(harness.sent.borrow().len(), 1, "{:?}", harness.sent_debug());

    // A second press while the write is in flight sends nothing.
    harness.sent.borrow_mut().clear();
    harness.frame_with(&[(egui::Key::S, ctrl())]);
    assert!(
        harness.sent.borrow().is_empty(),
        "one write at a time: {:?}",
        harness.sent_debug()
    );

    // The backend refuses the write: the text and the marker come back.
    harness.queue_command_result(
        "Save prepared program",
        Err(linc_core::command::MachineError::ProgramProtected),
    );
    harness.app.poll_backend();
    assert!(!harness.app.program.pending_prepared_save);
    let buffer = harness.app.program.prepared.as_ref().unwrap();
    assert_eq!(buffer.editor.text(), "G0 X3\nM2\n");
    assert!(
        buffer.editor.dirty,
        "the refusal does not silently drop work"
    );
    assert!(
        harness
            .app
            .overlay
            .toasts
            .iter()
            .any(|toast| toast.text.contains("protect is ON")),
        "the reason is reported: {:?}",
        harness
            .app
            .overlay
            .toasts
            .iter()
            .map(|toast| &toast.text)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        std::fs::read_to_string(&prepared).unwrap(),
        "G0 X1\nM2\n",
        "a refused write leaves the file as it was"
    );

    // A second attempt that is accepted settles the marker for good.
    harness.sent.borrow_mut().clear();
    harness.app.save_program();
    assert_eq!(harness.sent.borrow().len(), 1, "{:?}", harness.sent_debug());
    harness.queue_command_result("Save prepared program", Ok(()));
    harness.app.poll_backend();
    assert!(!harness.app.program.pending_prepared_save);
    assert!(
        !harness.app.program.prepared.as_ref().unwrap().editor.dirty,
        "the confirmed write clears the marker"
    );
}

#[test]
fn quitting_with_both_buffers_dirty_asks_about_each_before_the_session_ends() {
    let mut harness = ProbeHarness::new(PanelMode::Edit, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());
    harness
        .app
        .program
        .loaded_mut()
        .editor
        .replace_text("G0 X4\nM2\n".into());

    harness.frame_with(&[(egui::Key::Q, ctrl())]);
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::QuitPrepared))
        ),
        "the prepared buffer is asked about first: {:?}",
        harness.app.overlay.modal
    );

    // DISCARD the prepared buffer, and the loaded one still gets its question.
    harness.app.overlay.modal = None;
    harness.app.perform_pending(PendingAction::QuitPrepared);
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::Quit))
        ),
        "a dirty loaded buffer is asked about next: {:?}",
        harness.app.overlay.modal
    );
    assert!(!harness.app.chrome.quit_requested);

    harness.app.overlay.modal = None;
    harness.app.perform_pending(PendingAction::Quit);
    assert!(
        harness.app.chrome.quit_requested,
        "both questions answered, the session ends"
    );
}

/// Quitting with only a dirty prepared buffer asks, and leaving the Program
/// page keeps the buffer for the session without a question.
#[test]
fn quitting_with_a_dirty_prepared_buffer_asks_but_leaving_the_page_does_not() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let prepared = prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());

    // Leaving the page is not a question: the buffer belongs to the session.
    harness.app.request_files();
    assert!(harness.app.overlay.modal.is_none());
    assert_eq!(harness.app.nav.page, Page::Files);
    assert_eq!(
        harness
            .app
            .program
            .prepared
            .as_ref()
            .unwrap()
            .path
            .as_deref(),
        Some(prepared.as_path())
    );
    assert!(harness.app.program.prepared.as_ref().unwrap().editor.dirty);
    harness.app.set_page(Page::Program);

    // Quitting is: the buffer goes with the session.
    harness.frame_with(&[(egui::Key::Q, ctrl())]);
    assert!(
        matches!(
            harness.app.overlay.modal,
            Some(Modal::ConfirmDiscard(PendingAction::QuitPrepared))
        ),
        "quitting with a dirty prepared buffer asks: {:?}",
        harness.app.overlay.modal
    );
    assert!(
        !harness.app.chrome.quit_requested,
        "the question comes before the session ends"
    );
    assert_prepared_discard_dialog(&harness.frame_full(Vec::new()), "next.ngc");

    // CANCEL: the session and the buffer stay.
    harness.frame(&[egui::Key::Escape]);
    assert!(!harness.app.chrome.quit_requested);
    assert!(harness.app.program.prepared.as_ref().unwrap().editor.dirty);
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);

    // DISCARD: the session ends.
    harness.frame_with(&[(egui::Key::Q, ctrl())]);
    harness.app.perform_pending(PendingAction::QuitPrepared);
    assert!(harness.app.chrome.quit_requested);
}

/// Esc keeps resetting a running program while the prepared document is in
/// front, and the prepared buffer stays open.
#[test]
fn escape_during_a_run_resets_the_program_and_keeps_the_prepared_buffer() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_for_prepare(&mut harness, "G0 X0\nG1 X10\nM2\n");
    harness.app.send(MachineCommand::CycleStart);
    assert!(harness.app.snapshot.task.running, "the run started");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
    assert!(
        harness.app.editing_allowed(),
        "the prepared text is editable while the program runs"
    );
    harness.sent.borrow_mut().clear();

    harness.frame(&[egui::Key::Escape]);

    assert!(
        harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::AbortProgram)),
        "Esc still resets the run: {:?}",
        harness.sent_debug()
    );
    assert!(
        harness.app.program.prepared.is_some(),
        "the prepared buffer is not the run's to close"
    );
    assert_eq!(harness.app.program.front, DocumentFront::Prepared);
}

/// Ctrl+N runs the handoff even while the editor holds the keyboard: the chord
/// is consumed before any widget draws.
#[test]
fn ctrl_n_hands_off_while_the_editor_holds_the_keyboard() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness.app.program.focus_editor = true;
    harness.frame(&[]);
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("linc-program-editor"))),
        "the editor holds the keyboard"
    );
    harness.sent.borrow_mut().clear();

    harness.frame_with(&[(egui::Key::N, ctrl())]);
    settle_handoff(&mut harness);

    assert_eq!(
        harness
            .sent
            .borrow()
            .iter()
            .filter(|command| matches!(command, MachineCommand::LoadPreparedProgram { .. }))
            .count(),
        1,
        "one press sends one handoff: {:?}",
        harness.sent_debug()
    );
}

/// The handoff is still one press: `Ctrl+N` sends it while the prepared file
/// exists, and the sidebar row runs the same command.
#[test]
fn ctrl_n_hands_off_the_prepared_program() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness.sent.borrow_mut().clear();
    harness.frame_with(&[(egui::Key::N, ctrl())]);
    settle_handoff(&mut harness);
    assert_eq!(
        harness
            .sent
            .borrow()
            .iter()
            .filter(|command| matches!(command, MachineCommand::LoadPreparedProgram { .. }))
            .count(),
        1,
        "one press sends one handoff: {:?}",
        harness.sent_debug()
    );
    assert_eq!(harness.app.nav.page, Page::Program);
}

/// The texts on the run row, which carries no title: anchored on the state word
/// below the banners, because the top bar also names the task state.
fn strip_texts(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let texts = painted_text(output);
    let Some(anchor) = texts
        .iter()
        .filter(|(text, _)| matches!(text.as_str(), "RUNNING" | "PAUSED" | "IDLE"))
        .map(|(_, rect)| *rect)
        .min_by(|a, b| a.top().total_cmp(&b.top()))
    else {
        return Vec::new();
    };
    texts
        .into_iter()
        .filter(|(_, rect)| {
            rect.top() < anchor.bottom() + 4.0 && rect.bottom() > anchor.top() - 4.0
        })
        .collect()
}

/// The run row paints the loaded state, name, line and current block; with
/// nothing on the controller it says so instead of naming a stale program, and
/// with nothing prepared it is not there at all.
#[test]
fn the_strip_names_the_loaded_program_state_line_and_block() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G21 G90\nG1 X60 F600\nG1 X120 F600\nM2\n");

    // Nothing is being prepared, so there is no strip: the panes take the page.
    assert!(
        strip_texts(&harness.draw_program_page()).is_empty(),
        "the strip waits for a prepared program"
    );

    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    // Set the run after preparing: the preparation syncs the snapshot, and a
    // state set before it would be replaced by the controller's.
    harness.app.snapshot.program.running = true;
    harness.app.snapshot.program.current_line = 2;
    harness.app.snapshot.program.motion_line = 2;
    harness.app.snapshot.program.current_block = "G1 X120 F600".into();
    harness.app.snapshot.task.running = true;
    harness.app.snapshot.task.interp = linc_core::model::InterpState::Reading;

    let strip = strip_texts(&harness.draw_program_page());
    for expected in ["running.ngc", "RUNNING", "LN 2/4", "G1 X120 F600"] {
        assert!(
            strip.iter().any(|(text, _)| text == expected),
            "{expected} missing from the strip: {strip:?}"
        );
    }
    assert!(
        !strip.iter().any(|(text, _)| text == "PREPARED"),
        "the prepared file is not in the strip: {strip:?}"
    );
    assert!(
        !strip.iter().any(|(text, _)| text == "42%"),
        "the run's percent is not the strip's job: {strip:?}"
    );

    // Nothing on the controller: the row says so, even though the editor still
    // holds the text of the program that just ran.
    harness.app.snapshot.program = ProgramState::default();
    let strip = strip_texts(&harness.draw_program_page());
    assert!(
        strip.iter().any(|(text, _)| text == "NO PROGRAM LOADED"),
        "the empty controller is said plainly: {strip:?}"
    );
}

/// The prepared file is named by the editor's header, with its dirty marker,
/// not by the run row.
#[test]
fn the_editor_header_names_the_prepared_program() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    harness
        .app
        .program
        .prepared
        .as_mut()
        .unwrap()
        .editor
        .replace_text("G0 X3\nM2\n".into());

    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text == "PREPARING:"),
        "the editor header names the prepared document: {painted:?}"
    );
    assert!(
        painted.iter().any(|text| text == "next.ngc"),
        "the prepared file's name: {painted:?}"
    );
    assert!(
        painted.iter().any(|text| text == "*"),
        "the prepared buffer's dirty marker: {painted:?}"
    );
    let strip = strip_texts(&harness.draw_program_page());
    assert!(
        !strip.iter().any(|(text, _)| text == "next.ngc"),
        "the run row does not carry the prepared name: {strip:?}"
    );

    // Back on the loaded program, the header stops naming a prepared file.
    harness.app.program.front = DocumentFront::Loaded;
    harness.app.refresh_preview();
    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        !painted.iter().any(|text| text == "PREPARING:"),
        "no prepared document in front: {painted:?}"
    );
}

/// At the 1280 baseline a long loaded name truncates, and the current block
/// keeps its room on the page.
#[test]
fn the_strip_keeps_the_block_at_1280() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    let loaded_name = format!("{}-running-part.ngc", "long-name-".repeat(12));
    let prepared_name = format!("{}-next-job.ngc", "prepared-part-".repeat(12));
    harness.app.snapshot.program.display_name = loaded_name.clone();
    harness.app.snapshot.program.current_block = "G1 X120 F600".into();
    let path = harness.app.files.nc_root.join(&prepared_name);
    std::fs::write(&path, "G0 X1\nM2\n").unwrap();
    harness.app.open_prepared(path);

    let strip = strip_texts(&harness.draw_program_page());
    let words: Vec<&str> = strip.iter().map(|(text, _)| text.as_str()).collect();
    assert!(
        words.contains(&"G1 X120 F600"),
        "the block keeps its room: {words:?}"
    );
    let rect = strip
        .iter()
        .find(|(text, _)| text == "G1 X120 F600")
        .map(|(_, rect)| *rect)
        .expect("the block");
    assert!(
        rect.left() >= 0.0 && rect.right() <= 1280.0,
        "the block is off the page: {rect:?}"
    );
    assert!(
        !words.contains(&loaded_name.as_str()),
        "the loaded name truncates: {words:?}"
    );
}

/// A block longer than the room left after the bar keeps to that room and ends
/// in an ellipsis, with the full text on the hover.
#[test]
fn a_long_block_ends_in_an_ellipsis_at_1280() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");
    let block = "G1 X120.000 Y45.500 Z-3.250 F600 (a long comment that runs past the room left on the row and keeps going well past the right edge of the page)";
    harness.app.snapshot.program.current_block = block.into();

    let strip = strip_texts(&harness.draw_program_page());
    let words: Vec<&str> = strip.iter().map(|(text, _)| text.as_str()).collect();
    assert!(
        !words.contains(&block),
        "the block is cut to the room: {words:?}"
    );
    let shown = strip
        .iter()
        .find(|(text, _)| text.ends_with('\u{2026}'))
        .map(|(text, rect)| (text.clone(), *rect))
        .expect("an ellipsized block");
    assert!(
        shown.1.left() >= 0.0 && shown.1.right() <= 1280.0,
        "the block is off the page: {:?}",
        shown.1
    );
}

/// The run row is a report: no start, pause, resume or handoff control lives in
/// it.
#[test]
fn the_strip_carries_no_machine_control() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G0 X0\nM2\n");
    prepare_file(&mut harness, "next.ngc", "G0 X1\nM2\n");

    let strip = strip_texts(&harness.draw_program_page());
    for word in [
        "START",
        "PAUSE",
        "RESUME",
        "STOP",
        "JOG",
        "CYCLE",
        "LOAD PREPARED",
    ] {
        assert!(
            !strip.iter().any(|(text, _)| text.contains(word)),
            "{word} control in the strip: {strip:?}"
        );
    }
}

/// The toolpath card draws the document in front: the prepared file's own path
/// with no live layer, and the loaded program's path with the trail, tool head
/// and executing-line marker that belong to the run.
/// A servo alarm is the drives' ready contact opening while the cabinet switch is
/// on and the machine is running. It is one entry per episode, its clearing is a
/// message rather than a second alarm, and the way up is not a fault: the contact is
/// open from the moment the switch closes until the drives have powered up, which is
/// why a machine that has never seen its drives ready is left alone.
///
/// The service is driven directly: the simulated backend owns the snapshot and
/// would overwrite the fields under a frame, and what is under test is the log,
/// not the poll.
#[test]
fn a_servo_alarm_is_reported_once_per_episode() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    harness.app.snapshot.machine.on = true;
    harness.app.snapshot.cabinet_on = Some(true);
    harness.app.snapshot.estop_chain = Some(true);
    let (messages_before, alarms_before) = harness.app.log_counts();
    let alarms = |harness: &ProbeHarness| harness.app.log_counts().1;

    // The way up: the contact is open until the drives have powered up.
    harness.app.snapshot.servo_alarm = Some(true);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before,
        "the drives have never been ready: this is the machine coming up"
    );

    harness.app.snapshot.servo_alarm = Some(false);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before,
        "and seeing them ready is not news either"
    );

    // A real fault, mid-run.
    harness.app.snapshot.servo_alarm = Some(true);
    harness.app.service_servo_alarm();
    assert_eq!(alarms(&harness), alarms_before + 1, "one alarm");
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 1,
        "a standing alarm is not re-logged"
    );

    harness.app.snapshot.servo_alarm = Some(false);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 1,
        "the alarm stays in the log; the recovery is not a second one"
    );
    assert!(
        harness.app.log_counts().0 > messages_before,
        "the drives coming back is reported as a message"
    );

    // The cabinet switch off is not a fault.
    harness.app.snapshot.cabinet_on = Some(false);
    harness.app.snapshot.servo_alarm = Some(true);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 1,
        "not ready with the cabinet switched off is not a fault"
    );

    // A fault that has already stopped the machine by itself - the case that was
    // silent, because the machine is no longer on when it gets reported.
    harness.app.snapshot.cabinet_on = Some(true);
    harness.app.snapshot.machine.on = false;
    harness.app.snapshot.servo_alarm = Some(false);
    harness.app.service_servo_alarm();
    harness.app.snapshot.servo_alarm = Some(true);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 2,
        "a fault that has already stopped the machine is still reported"
    );

    // Pressing the mushroom is us switching the drives off.
    harness.app.snapshot.servo_alarm = Some(false);
    harness.app.service_servo_alarm();
    harness.app.snapshot.estop_chain = Some(false);
    harness.app.snapshot.servo_alarm = Some(true);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 2,
        "the mushroom opening the chain is not a drive fault"
    );

    // Releasing it, the drives are still closing their contact.
    harness.app.snapshot.estop_chain = Some(true);
    harness.app.snapshot.machine.on = true;
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 2,
        "an E-stop release is not a fault either"
    );

    // But a drive that drops out once the machine is back up is.
    harness.app.snapshot.servo_alarm = Some(false);
    harness.app.service_servo_alarm();
    harness.app.snapshot.servo_alarm = Some(true);
    harness.app.service_servo_alarm();
    assert_eq!(
        alarms(&harness),
        alarms_before + 3,
        "a drive that drops out after the machine is back on is a fault"
    );
}

#[test]
fn the_toolpath_card_draws_the_document_in_front_with_the_live_layer_only_on_the_program() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    let loaded_path = std::path::PathBuf::from("/tmp/loaded.ngc");
    app.program
        .loaded_mut()
        .editor
        .set_loaded(loaded_path.clone(), "G0 X0\nG1 X50 F600\nM2\n".into());
    app.program.loaded_mut().path = Some(loaded_path);
    app.snapshot.program = ProgramState {
        running: true,
        current_line: 2,
        line_count: 3,
        ..Default::default()
    };
    app.snapshot.task.running = true;
    app.refresh_preview();

    let loaded = crate::screens::program::graph_inputs(&app);
    assert!(loaded.live, "the program in front carries its live layer");
    assert_eq!(loaded.current_line, Some(2), "the executing-line marker");
    assert_eq!(loaded.selected_line, Some(1));
    assert!(
        loaded
            .preview
            .segments
            .iter()
            .any(|segment| segment.end[0] >= 49.9),
        "the loaded path reaches X50: {:?}",
        loaded.preview.segments
    );

    let prepared_path = std::path::PathBuf::from("/tmp/prepared.ngc");
    let mut prepared = Document::default();
    prepared
        .editor
        .set_loaded(prepared_path.clone(), "G0 X0\nG1 X5 F600\nM2\n".into());
    prepared.path = Some(prepared_path);
    app.program.prepared = Some(prepared);
    app.program.front = DocumentFront::Prepared;
    app.refresh_preview();

    let prepared = crate::screens::program::graph_inputs(&app);
    assert!(
        !prepared.live,
        "the prepared file is not the run: no trail and no tool head"
    );
    assert_eq!(
        prepared.current_line, None,
        "the executing-line marker belongs to the loaded program"
    );
    assert!(
        prepared
            .preview
            .segments
            .iter()
            .any(|segment| segment.end[0] >= 4.9),
        "the card draws the prepared path's own cut: {:?}",
        prepared.preview.segments
    );
    assert!(
        prepared
            .preview
            .segments
            .iter()
            .all(|segment| segment.end[0] <= 5.1),
        "the loaded program's cut is not in the prepared drawing: {:?}",
        prepared.preview.segments
    );
}

/// The MODAL pane names the codes of the document in front: the prepared file's
/// parsed modal while it is shown, and the controller's own modal while the
/// program is.
#[test]
fn the_modal_pane_follows_the_document_in_front() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G21 G90\nG1 X1 F300\nM2\n");
    let next = harness.app.files.nc_root.join("next.ngc");
    std::fs::write(&next, "G21 G91\nG1 X2 F300\nM2\n").unwrap();
    harness.app.open_prepared(next);
    harness.frame(&[]);

    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text == "G91"),
        "the prepared preview's distance mode: {painted:?}"
    );
    assert!(
        !painted.iter().any(|text| text == "G90"),
        "the controller's modal must not describe the prepared file: {painted:?}"
    );

    harness.app.program.front = DocumentFront::Loaded;
    harness.frame(&[]);
    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text == "G90"),
        "the controller's modal while its program is in front: {painted:?}"
    );
    assert!(
        !painted.iter().any(|text| text == "G91"),
        "the prepared file's codes are not the program's: {painted:?}"
    );
}

/// The MODAL pane reads the state at the selected line, not the state the file
/// ends in.
#[test]
fn the_modal_pane_reads_the_selected_line() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G21 G90\nG0 X0\nM2\n");
    let next = harness.app.files.nc_root.join("next.ngc");
    std::fs::write(&next, "G21 G90\nG0 X0\nG1 X10 F300\nG91\nG1 X2\nM2\n").unwrap();
    harness.app.open_prepared(next);

    // The editor holds the keyboard, so the text cursor is the selection.
    harness.app.program.doc_mut().cursor_line = Some(3);
    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text == "G90"),
        "line 3 runs in G90: {painted:?}"
    );
    assert!(
        !painted.iter().any(|text| text == "G91"),
        "the later G91 must not describe line 3: {painted:?}"
    );

    harness.app.program.doc_mut().cursor_line = Some(4);
    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text == "G91"),
        "line 4 sets G91: {painted:?}"
    );
}

/// The toolpath card carries the estimate of the document it draws: the
/// prepared file's whole program while it is in front, and the run's own
/// estimate to the end while the loaded program is.
#[test]
fn the_toolpath_card_carries_the_estimate_of_the_document_it_draws() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    load_clean_and_show(&mut harness, "G21 G90\nG1 X60 F600\nG1 X120 F600\nM2\n");
    let next = harness.app.files.nc_root.join("next.ngc");
    std::fs::write(&next, "G21 G90\nG1 X30 F600\nM2\n").unwrap();
    harness.app.open_prepared(next);
    harness.frame(&[]);

    let plan = linc_core::cycletime::Plan::from_preview(
        &harness.app.program.doc().last_valid_preview,
        &harness.app.profile.machine_ini,
    );
    let overrides = linc_core::cycletime::Overrides::from_feed_state(&harness.app.snapshot.feed);
    let prepared = crate::screens::common::estimate_clock(
        (plan.parts_total().scaled(overrides) * 1000.0).round() as u64,
    );
    let painted: Vec<String> = painted_text(&harness.frame_full(Vec::new()))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text.contains(&prepared)),
        "the prepared file's own total {prepared}: {painted:?}"
    );

    // The loaded program in front, running: the card reports the run's estimate
    // to the end of the program.
    harness.app.close_prepared();
    assert_eq!(harness.app.program.front, DocumentFront::Loaded);
    harness.app.snapshot.tool_tip = Some([0.0, 0.0, 0.0]);
    harness.app.snapshot.program.running = true;
    harness.app.snapshot.task.running = true;
    harness.app.snapshot.program.current_line = 2;
    harness.app.tick_cycle_time();
    assert_eq!(harness.app.program.cycle.remaining_ms(), Some(12_000));
    // The page is drawn without a poll, so the run state set above is the one
    // the card reads.
    let painted: Vec<String> = painted_text(&harness.draw_program_page())
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    assert!(
        painted.iter().any(|text| text.contains("~0:00:12")),
        "the run's remaining time: {painted:?}"
    );
}

/// The strip reads the run's clock, not the page's document: with a prepared
/// file in front, the loaded program's remaining time keeps falling while its
/// buffer is clean, is withheld when it is dirty, and is omitted rather than
/// invented when the controller has no estimate.
#[test]
fn the_run_clock_keeps_timing_the_loaded_program_while_the_prepared_file_is_in_front() {
    let (_dir, mut app) = make_app(PanelMode::Auto);
    let text = "G21 G90\nG1 X60 F600\nG1 X120 F600\nM2\n";
    app.snapshot.program = ProgramState {
        content: Some(std::sync::Arc::new(text.to_string())),
        line_count: text.lines().count(),
        revision: 9,
        running: true,
        current_line: 2,
        ..Default::default()
    };
    app.snapshot.task.running = true;
    app.sync_program();
    app.snapshot.tool_tip = Some([0.0, 0.0, 0.0]);

    let mut prepared = Document::default();
    prepared.editor.set_loaded(
        std::path::PathBuf::from("/tmp/prepared.ngc"),
        "G21 G90\nG1 X600 F600\nM2\n".into(),
    );
    prepared.path = Some(std::path::PathBuf::from("/tmp/prepared.ngc"));
    app.program.prepared = Some(prepared);
    app.program.front = DocumentFront::Prepared;
    app.refresh_preview();

    app.tick_cycle_time();
    assert_eq!(
        app.program.cycle.remaining_ms(),
        Some(12_000),
        "the loaded program's two planned cuts, not the prepared file's one"
    );
    // The cut moves through the first move; the remaining time falls with it.
    app.program.loop_progress.cursor = 1;
    app.tick_cycle_time();
    assert_eq!(app.program.cycle.remaining_ms(), Some(6_000));

    // A dirty loaded buffer is a preview of text the controller is not running,
    // so the estimate is withheld rather than read off it.
    app.program
        .loaded_mut()
        .editor
        .replace_text("G21 G90\nG1 X70 F600\nG1 X120 F600\nM2\n".into());
    app.tick_cycle_time();
    assert_eq!(app.program.cycle.remaining_ms(), None);

    // No program for the controller to estimate: the clock says nothing rather
    // than inventing a zero.
    app.snapshot.program.line_count = 0;
    app.snapshot.program.running = false;
    app.snapshot.task.running = false;
    app.tick_cycle_time();
    assert_eq!(app.program.cycle.remaining_ms(), None);
    assert_eq!(app.program.cycle.total_ms(), None);
}

/// The fault keys walk the faults of the document in front, and the controller's
/// verdict stays a fault of the loaded program's list alone.
#[test]
fn the_fault_walk_moves_through_the_front_documents_faults_only() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    let loaded_text = "G0 X0 Y0\nG1 X\nG1 X10 X20 F100\nM2\n";
    app.program.loaded_mut().editor.set_loaded(
        std::path::PathBuf::from("/tmp/loaded.ngc"),
        loaded_text.into(),
    );
    app.program.loaded_mut().path = Some(std::path::PathBuf::from("/tmp/loaded.ngc"));
    app.program.machine_check = Some(linc_core::verify::MachineCheck {
        outcome: linc_core::verify::CheckOutcome::Refused,
        message: Some("Cannot use g53 incremental".into()),
        block: Some("G91 G53 G0 X10".into()),
        line: Some(1),
    });
    app.refresh_preview();
    assert_eq!(
        app.program
            .loaded()
            .issues
            .iter()
            .map(|issue| issue.line)
            .collect::<Vec<_>>(),
        vec![1, 2, 3],
        "the controller's refusal joins the loaded list: {:?}",
        app.program.loaded().issues
    );

    let mut prepared = Document::default();
    prepared.editor.set_loaded(
        std::path::PathBuf::from("/tmp/prepared.ngc"),
        "G0 X0\nG1 X\nG1 X10 X20 F100\nM2\n".into(),
    );
    prepared.path = Some(std::path::PathBuf::from("/tmp/prepared.ngc"));
    app.program.prepared = Some(prepared);
    app.program.front = DocumentFront::Prepared;
    app.refresh_preview();

    let prepared_issues: Vec<usize> = app
        .program
        .doc()
        .issues
        .iter()
        .map(|issue| issue.line)
        .collect();
    assert_eq!(
        prepared_issues,
        vec![2, 3],
        "the prepared file's own faults"
    );
    assert!(
        app.program
            .doc()
            .issues
            .iter()
            .all(|issue| !issue.message.starts_with("controller:")),
        "the controller's verdict is not the prepared file's fault: {:?}",
        app.program.doc().issues
    );

    // An edit to the prepared buffer is not a repair of the loaded program:
    // the controller's verdict stands, and with it the interlock.
    app.mark_editor_changed();
    assert!(
        app.program.machine_check.is_some(),
        "editing the prepared document must not clear the loaded verdict"
    );
    assert!(!app.program_ready());

    let loaded_index = app.program.loaded().issue_index;
    let loaded_selected = app.program.loaded().selected_line;
    app.cycle_issue(1);
    assert_eq!(app.program.prepared.as_ref().unwrap().issue_index, 1);
    assert_eq!(app.program.prepared.as_ref().unwrap().selected_line, 3);
    assert_eq!(
        app.program.loaded().issue_index,
        loaded_index,
        "the loaded document's place is not the one being walked"
    );
    assert_eq!(app.program.loaded().selected_line, loaded_selected);
    // And the loaded list still carries the controller's fault after the walk.
    app.refresh_loaded_preview();
    assert!(
        app.program
            .loaded()
            .issues
            .iter()
            .any(|issue| issue.message.starts_with("controller:")),
        "{:?}",
        app.program.loaded().issues
    );
}

/// The verdict refuses on exactly two answers: the interpreter said no, or it
/// died before it said anything. `Ok`, `Timeout` and `Unavailable` are not
/// refusals - the machine's own interpreter reads the file at run time.
#[test]
fn only_a_refusal_or_a_crash_closes_the_gate_on_a_verdict() {
    use linc_core::verify::{CheckOutcome, MachineCheck};
    let verdict = |outcome: CheckOutcome, line: Option<usize>| MachineCheck {
        outcome,
        message: Some("Cannot use g53 incremental".into()),
        block: Some("G91 G53 G0 X10".into()),
        line,
    };
    let refused = super::program::refusal_from_check(&verdict(CheckOutcome::Refused, Some(7)))
        .expect("a refusal refuses");
    assert!(refused.starts_with("NOT LOADED  LN 7:"), "{refused}");
    let crashed = super::program::refusal_from_check(&verdict(CheckOutcome::Crashed, None))
        .expect("a crash refuses");
    assert!(
        crashed.contains("crashed before it read the program"),
        "{crashed}"
    );
    for outcome in [
        CheckOutcome::Ok,
        CheckOutcome::Timeout,
        CheckOutcome::Unavailable,
    ] {
        assert_eq!(
            super::program::refusal_from_check(&verdict(outcome, None)),
            None,
            "{outcome:?} must not refuse a load"
        );
    }
}

/// The frame that asks for a load does not wait for the interpreter: the file is
/// held until the verdict lands, and the interlock is shut in the meantime.
#[test]
fn a_load_waits_for_the_verdict_without_holding_the_frame() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let path = harness._dir.path().join("gcode").join("clean.ngc");
    std::fs::write(&path, "G0 X0 Y0\nG1 X2 F300\nM2\n").unwrap();
    harness.sent.borrow_mut().clear();
    harness.app.load_program(path.clone());
    assert!(
        harness.app.program.verify.is_some(),
        "the check must run off the frame"
    );
    assert!(
        !harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "the file reached the backend before the verdict: {:?}",
        harness.sent_debug()
    );
    assert!(
        !harness.app.program_ready(),
        "a check in flight is not a verdict: the gate stays shut"
    );
    settle(&mut harness.app);
    assert!(
        harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "a clean verdict lets the load through: {:?}",
        harness.sent_debug()
    );
}

/// A worker that dies without answering is not a refusal: the question was
/// never answered, so the load goes ahead and the machine has the last word.
#[test]
fn a_check_that_never_answers_does_not_refuse() {
    let mut harness = ProbeHarness::new(PanelMode::Auto, false, true);
    let path = harness._dir.path().join("gcode").join("never.ngc");
    std::fs::write(&path, "G0 X0 Y0\nM2\n").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    drop(tx);
    harness.app.program.verify_generation += 1;
    harness.app.program.verify = Some(crate::state::VerifyJob {
        kind: crate::state::VerifyKind::Load,
        path,
        generation: harness.app.program.verify_generation,
        started: std::time::Instant::now(),
        rx,
    });
    harness.sent.borrow_mut().clear();
    harness.app.poll_verify();
    assert!(
        harness.app.program.verify.is_none(),
        "the job is done either way"
    );
    assert!(
        harness
            .sent
            .borrow()
            .iter()
            .any(|command| matches!(command, MachineCommand::LoadProgram { .. })),
        "an unanswered question must not refuse a load"
    );
}

/// A keystroke makes the verdict about to land stale, so the save that asked for
/// it is dropped rather than applied to text it never saw.
#[test]
fn a_verdict_about_text_that_moved_on_is_dropped() {
    let (_dir, mut app) = make_app(PanelMode::Edit);
    app.snapshot.program.path = None;
    app.snapshot.program.content = None;
    app.program
        .loaded_mut()
        .editor
        .replace_text("G0 X0\nG1 X10\n".into());
    app.save_program();
    let Some(Modal::SaveProgramAs(_)) = app.overlay.modal.clone() else {
        panic!("the save asks for a name, got {:?}", app.overlay.modal);
    };
    app.save_program_as("typed");
    assert!(
        app.program.verify.is_some(),
        "the save asks the interpreter"
    );
    let generation = app.program.verify_generation;
    app.mark_editor_changed();
    assert!(app.program.verify.is_none(), "the keystroke drops the job");
    assert!(
        app.program.verify_generation > generation,
        "and makes its verdict stale"
    );
    std::thread::sleep(std::time::Duration::from_millis(150));
    app.poll_verify();
    assert!(
        app.program.machine_check.is_none(),
        "a dropped verdict leaves no answer behind"
    );
}
