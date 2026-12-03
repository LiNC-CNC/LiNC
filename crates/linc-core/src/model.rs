//! Machine state shared by the UI, backends and panel service.
//!
//! The model is deliberately data-only. Nothing here touches HAL, NML, the
//! filesystem or an egui context.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::faults::ProbeTripFault;

pub const MAX_EVENT_LOG: usize = 1000;

/// Ordered axis map. Axis order is the LinuxCNC `COORDINATES` order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AxisMap<T> {
    entries: Vec<(String, T)>,
}

impl<T> AxisMap<T> {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn from_entries(entries: impl IntoIterator<Item = (String, T)>) -> Self {
        Self {
            entries: entries.into_iter().collect(),
        }
    }

    pub fn insert(&mut self, axis: impl Into<String>, value: T) {
        let axis = axis.into();
        if let Some((_, slot)) = self.entries.iter_mut().find(|(name, _)| *name == axis) {
            *slot = value;
        } else {
            self.entries.push((axis, value));
        }
    }

    pub fn get(&self, axis: &str) -> Option<&T> {
        self.entries
            .iter()
            .find(|(name, _)| name == axis)
            .map(|(_, value)| value)
    }

    pub fn get_mut(&mut self, axis: &str) -> Option<&mut T> {
        self.entries
            .iter_mut()
            .find(|(name, _)| name == axis)
            .map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &T)> {
        self.entries
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<T: Clone> AxisMap<T> {
    pub fn values(&self) -> Vec<T> {
        self.entries
            .iter()
            .map(|(_, value)| value.clone())
            .collect()
    }

    pub fn mapped<U>(&self, mut f: impl FnMut(&str, &T) -> U) -> AxisMap<U> {
        AxisMap::from_entries(
            self.entries
                .iter()
                .map(|(name, value)| (name.clone(), f(name, value))),
        )
    }
}

impl<T: Default + Clone> AxisMap<T> {
    pub fn zeros_like(&self) -> Self {
        self.mapped(|_, _| T::default())
    }
}

impl AxisMap<f64> {
    pub fn all_zero(&self) -> bool {
        self.iter().all(|(_, value)| value.abs() < 1e-12)
    }

    pub fn add(&self, other: &Self) -> Self {
        self.mapped(|name, value| value + other.get(name).copied().unwrap_or(0.0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineVariant {
    Mill,
    Lathe,
}

impl MachineVariant {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mill => "MILL",
            Self::Lathe => "LATHE",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PanelMode {
    Edit,
    Auto,
    Mdi,
    Jog,
    Inc,
    Mpg,
    Home,
    ProgHome,
}

impl PanelMode {
    pub const ALL: [PanelMode; 8] = [
        PanelMode::Edit,
        PanelMode::Auto,
        PanelMode::Mdi,
        PanelMode::Jog,
        PanelMode::Inc,
        PanelMode::Mpg,
        PanelMode::Home,
        PanelMode::ProgHome,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Edit => "EDIT",
            Self::Auto => "AUTO",
            Self::Mdi => "MDI",
            Self::Jog => "JOG",
            Self::Inc => "INC",
            Self::Mpg => "MPG",
            Self::Home => "HOME",
            Self::ProgHome => "PROG.HOME",
        }
    }

    pub fn is_manual(self) -> bool {
        matches!(self, Self::Jog | Self::Inc | Self::Mpg)
    }
}

/// Result of decoding the physical one-hot mode inputs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PanelModeValidity {
    Valid(PanelMode),
    /// Zero or multiple inputs active. Fails closed to `Unknown`.
    Invalid(Vec<PanelMode>),
    /// The panel link is down or the snapshot is stale.
    #[default]
    Unknown,
}

impl PanelModeValidity {
    pub fn mode(&self) -> Option<PanelMode> {
        match self {
            Self::Valid(mode) => Some(*mode),
            Self::Invalid(_) | Self::Unknown => None,
        }
    }

    pub fn is_valid(&self) -> bool {
        matches!(self, Self::Valid(_))
    }

    pub fn label(&self) -> &'static str {
        self.mode().map(PanelMode::label).unwrap_or("UNKNOWN")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskMode {
    Manual,
    Auto,
    Mdi,
    Unknown,
}

impl TaskMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "MANUAL",
            Self::Auto => "AUTO",
            Self::Mdi => "MDI",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterpState {
    Idle,
    Reading,
    Paused,
    Waiting,
    Unknown,
}

impl InterpState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Reading => "READING",
            Self::Paused => "PAUSED",
            Self::Waiting => "WAITING",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachinePower {
    On,
    Off,
    Estop,
    EstopReset,
    Unknown,
}

impl MachinePower {
    pub fn label(self) -> &'static str {
        match self {
            Self::On => "ON",
            Self::Off => "OFF",
            Self::Estop => "E-STOP",
            Self::EstopReset => "E-STOP RESET",
            Self::Unknown => "UNKNOWN",
        }
    }
}

/// What kind of move the machine is executing right now.
///
/// LinuxCNC distinguishes six; the display needs two questions answered: is it
/// cutting (following error is a meaningful number) and is it a rapid (the
/// picture should say so).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionKind {
    #[default]
    None,
    Traverse,
    Feed,
    ArcFeed,
    ToolChange,
    Probing,
    IndexRotary,
}

impl MotionKind {
    /// A move that removes material: the ones whose following error means
    /// something. A rapid's error is the machine catching up with itself.
    pub fn is_cutting(self) -> bool {
        matches!(self, Self::Feed | Self::ArcFeed)
    }

    /// A rapid: no cut, so the graphs step back and let the machine be watched.
    pub fn is_rapid(self) -> bool {
        matches!(self, Self::Traverse)
    }

    /// From LinuxCNC's `EMC_MOTION_TYPE_*` codes `motion_types.h`.
    pub fn from_linuxcnc(code: i32) -> Self {
        match code {
            1 => Self::Traverse,
            2 => Self::Feed,
            3 => Self::ArcFeed,
            4 => Self::ToolChange,
            5 => Self::Probing,
            6 => Self::IndexRotary,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskState {
    pub power: MachinePower,
    pub mode: TaskMode,
    pub interp: InterpState,
    pub paused: bool,
    pub running: bool,
    pub program_started: bool,
    pub motion_active: bool,
}

impl Default for TaskState {
    fn default() -> Self {
        Self {
            power: MachinePower::Unknown,
            mode: TaskMode::Unknown,
            interp: InterpState::Unknown,
            paused: false,
            running: false,
            program_started: false,
            motion_active: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LimitSide {
    Min,
    Max,
}

impl LimitSide {
    /// Signed multiplier that moves away from the tripped switch.
    pub fn away(self) -> f64 {
        match self {
            Self::Max => -1.0,
            Self::Min => 1.0,
        }
    }
}

/// One joint's limit inputs.
///
/// The four bits are kept together because the status bar already shows soft
/// limits beside hard ones, and dropping the soft pair to make room for the
/// recovery side would be a regression. Recovery reads only `hard_side()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitState {
    pub min_hard: bool,
    pub max_hard: bool,
    pub min_soft: bool,
    pub max_soft: bool,
}

impl LimitState {
    /// The tripped hard side, if any. A joint cannot physically sit on both;
    /// `Min` wins if a controller reports both in the same poll.
    pub fn hard_side(self) -> Option<LimitSide> {
        if self.min_hard {
            Some(LimitSide::Min)
        } else if self.max_hard {
            Some(LimitSide::Max)
        } else {
            None
        }
    }

    pub fn any(self) -> bool {
        self.min_hard || self.max_hard || self.min_soft || self.max_soft
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MachineState {
    pub on: bool,
    pub estop: bool,
    pub homed: AxisMap<bool>,
    pub homing: AxisMap<bool>,
    pub homing_sequence: Vec<u32>,
    /// Limit inputs per axis, from the controller's joint status.
    pub limits: AxisMap<LimitState>,
    /// The controller's limits override is armed per joint. LinuxCNC clears it
    /// when the jog it allowed finishes.
    pub overridden: AxisMap<bool>,
    pub fault: bool,
    pub force_homing: bool,
    pub following_error: AxisMap<f64>,
    pub servo_load: AxisMap<f64>,
    pub commanded: AxisMap<f64>,
    pub actual: AxisMap<f64>,
    pub coolant_flood: bool,
    pub coolant_mist: bool,
    pub lube: bool,
    pub lube_level_ok: bool,
    pub door_closed: bool,
    pub tool_change_active: bool,
    pub echo_serial: u64,
    pub command_age_ms: u64,
    pub status_age_ms: u64,
    pub nml_command_connected: bool,
    pub nml_status_connected: bool,
    pub hal_thread_ok: bool,
}

impl Default for MachineState {
    fn default() -> Self {
        Self {
            on: false,
            estop: true,
            homed: AxisMap::new(),
            homing: AxisMap::new(),
            homing_sequence: Vec::new(),
            limits: AxisMap::new(),
            overridden: AxisMap::new(),
            fault: false,
            force_homing: false,
            following_error: AxisMap::new(),
            servo_load: AxisMap::new(),
            commanded: AxisMap::new(),
            actual: AxisMap::new(),
            coolant_flood: false,
            coolant_mist: false,
            lube: false,
            lube_level_ok: true,
            door_closed: true,
            tool_change_active: false,
            echo_serial: 0,
            command_age_ms: 0,
            status_age_ms: 0,
            nml_command_connected: true,
            nml_status_connected: true,
            hal_thread_ok: true,
        }
    }
}

impl MachineState {
    /// The columns and order the status bar has always shown.
    pub fn limit_labels(&self) -> Vec<String> {
        let mut labels = Vec::new();
        for (axis, limit) in self.limits.iter() {
            if limit.min_hard {
                labels.push(format!("{axis}-"));
            }
            if limit.max_hard {
                labels.push(format!("{axis}+"));
            }
            if limit.min_soft {
                labels.push(format!("{axis} MIN"));
            }
            if limit.max_soft {
                labels.push(format!("{axis} MAX"));
            }
        }
        labels
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PositionSet {
    pub work: f64,
    pub machine: f64,
    pub dtg: f64,
    pub velocity: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Positions {
    pub axes: AxisMap<PositionSet>,
    pub units: String,
    pub angular_units: String,
    pub lathe_diameter_mode: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkOffset {
    pub index: u8,
    pub values: AxisMap<f64>,
    pub rotation: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkOffsetSet {
    pub offsets: Vec<WorkOffset>,
    pub g92: AxisMap<f64>,
    pub active_index: Option<u8>,
    pub revision: u64,
}

impl Default for WorkOffsetSet {
    fn default() -> Self {
        Self {
            offsets: Vec::new(),
            g92: AxisMap::new(),
            active_index: None,
            revision: 0,
        }
    }
}

/// The nine work systems, `1..=9` to `G54..G59.3`, the way the controller
/// numbers them. Anything outside the range is not a system.
pub fn wcs_name(index: u8) -> String {
    match index {
        1 => "G54".into(),
        2 => "G55".into(),
        3 => "G56".into(),
        4 => "G57".into(),
        5 => "G58".into(),
        6 => "G59".into(),
        7 => "G59.1".into(),
        8 => "G59.2".into(),
        9 => "G59.3".into(),
        other => format!("WCS{other}"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ToolColumn {
    T,
    P,
    Z,
    D,
    R,
    X,
    Y,
    I,
    J,
    Q,
    F,
    B,
    A,
    C,
    U,
    V,
    W,
    H,
    E,
    K,
}

impl ToolColumn {
    pub fn parse(c: char) -> Option<Self> {
        Some(match c.to_ascii_uppercase() {
            'T' => Self::T,
            'P' => Self::P,
            'Z' => Self::Z,
            'D' => Self::D,
            'R' => Self::R,
            'X' => Self::X,
            'Y' => Self::Y,
            'I' => Self::I,
            'J' => Self::J,
            'Q' => Self::Q,
            'F' => Self::F,
            'B' => Self::B,
            'A' => Self::A,
            'C' => Self::C,
            'U' => Self::U,
            'V' => Self::V,
            'W' => Self::W,
            'H' => Self::H,
            'E' => Self::E,
            'K' => Self::K,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::T => "T",
            Self::P => "P",
            Self::Z => "Z",
            Self::D => "D",
            Self::R => "R",
            Self::X => "X",
            Self::Y => "Y",
            Self::I => "I",
            Self::J => "J",
            Self::Q => "Q",
            Self::F => "F",
            Self::B => "B",
            Self::A => "A",
            Self::C => "C",
            Self::U => "U",
            Self::V => "V",
            Self::W => "W",
            Self::H => "H",
            Self::E => "E",
            Self::K => "K",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolChangerKind {
    Manual,
    Atc,
    Turret,
}

impl ToolChangerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "MANUAL CHANGER",
            Self::Atc => "ATC",
            Self::Turret => "POWER TURRET",
        }
    }

    pub fn uses_pockets(self) -> bool {
        !matches!(self, Self::Manual)
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "manual" => Some(Self::Manual),
            "atc" => Some(Self::Atc),
            "turret" => Some(Self::Turret),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolGeometry {
    pub values: AxisMap<f64>,
    pub diameter: Option<f64>,
    pub length: Option<f64>,
    pub nose_radius: Option<f64>,
    pub orientation: Option<u8>,
    pub front_angle: Option<f64>,
    pub back_angle: Option<f64>,
    pub wear: AxisMap<f64>,
}

impl Default for ToolGeometry {
    fn default() -> Self {
        Self {
            values: AxisMap::new(),
            diameter: None,
            length: None,
            nose_radius: None,
            orientation: None,
            front_angle: None,
            back_angle: None,
            wear: AxisMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolRow {
    pub tool: u16,
    pub pocket: Option<u16>,
    pub description: String,
    pub geometry: ToolGeometry,
    pub kind: String,
}

impl ToolRow {
    pub fn new(tool: u16) -> Self {
        Self {
            tool,
            pocket: None,
            description: String::new(),
            geometry: ToolGeometry::default(),
            kind: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolTableState {
    pub path: PathBuf,
    pub columns: Vec<ToolColumn>,
    pub rows: Vec<ToolRow>,
    pub revision: u64,
    pub changer: ToolChangerKind,
    pub error: Option<String>,
}

impl Default for ToolTableState {
    fn default() -> Self {
        Self {
            path: PathBuf::new(),
            columns: Vec::new(),
            rows: Vec::new(),
            revision: 0,
            changer: ToolChangerKind::Manual,
            error: None,
        }
    }
}

/// State of the optional Loobric tool-table sync.
///
/// Loobric has no Rust binding, so LiNC runs the official Python client as a
/// subprocess. This is the operator-facing view of that run: the last result,
/// when it ran, and whether a pulled table is still waiting for an idle
/// interpreter before it can be reloaded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoobricStatus {
    pub enabled: bool,
    pub running: bool,
    /// A sync is owed (a startup sync, or a tool-table write) but waits for an
    /// idle interpreter. A client run rewrites `tool.tbl`, and a table that
    /// changes under a running program changes the offsets the next tool change
    /// reads, so the wrapper defers it instead of racing the program.
    #[serde(default)]
    pub sync_pending: bool,
    /// Monotonic count of finished runs, so the backend wrapper can tell a
    /// fresh result from one it has already handled.
    pub completed_runs: u64,
    pub last_ok: Option<bool>,
    pub message: String,
    pub last_attempt_ms: Option<u64>,
    pub last_success_ms: Option<u64>,
    /// The client wrote the tool table during the last run.
    pub file_changed: bool,
    /// Revision of the table the client left behind, when it could be read.
    pub file_revision: Option<u64>,
    /// A pulled table has not reached the controller yet because the
    /// interpreter was not idle.
    #[serde(default)]
    pub reload_pending: bool,
}

/// State of the optional `[network]` external-link supervisor.
///
/// The link is the machine's internet path (WiFi radio, or a second NIC). The
/// supervisor keeps it down while the machine can move (see [`Self::safe`]),
/// brings it up only for a client run that needs it, and publishes what each
/// transition cost. A value of `None` means "not measured yet", never "zero".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NetworkStatus {
    pub enabled: bool,
    /// `wifi` or `ethernet`, as declared in the profile.
    pub kind: String,
    pub interface: String,
    /// Last observed state of the external link. `None` before the first probe.
    pub link_up: Option<bool>,
    /// The interlock reading: the link is verified down, the settle window has
    /// elapsed and no run holds a lease. Motion is gated on this, so it stays
    /// `false` until the first down cycle completes and whenever a client run
    /// needs the link.
    pub safe: bool,
    /// Why the link is up, when a lease holds it (`loobric`).
    pub lease: Option<String>,
    /// A measurement cycle is running right now.
    pub measuring: bool,
    /// When the last completed cycle started, in epoch milliseconds.
    pub last_measure_ms: Option<u64>,
    /// How long the down command took to return.
    pub down_ms: Option<u64>,
    /// How long the link took to read down after that command returned.
    pub verify_ms: Option<u64>,
    /// The settle window used before sampling quiet.
    pub settle_ms: Option<u64>,
    /// How long the up command took to return.
    pub up_ms: Option<u64>,
    /// Device interrupts per second, sampled while the link was up and after it
    /// went down. The pair is the evidence that the toggle bought quiet.
    pub irq_per_s_up: Option<f64>,
    pub irq_per_s_down: Option<f64>,
    /// Received packets per second, same two samples.
    pub rx_per_s_up: Option<f64>,
    pub rx_per_s_down: Option<f64>,
    pub message: String,
    /// The configured interface is not the one carrying the default route, so
    /// taking it down would not actually stop internet traffic.
    #[serde(default)]
    pub route_mismatch: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpindleState {
    pub index: usize,
    pub name: String,
    /// Programmed S word, in RPM.
    pub commanded_speed: f64,
    /// True feedback in RPM, from the configured `[hal.pins] spindle_speed`
    /// (LinuxCNC `spindle.N.speed-in` is rotations per second).
    pub actual_speed: f64,
    pub load: Option<f64>,
    pub override_factor: f64,
    pub direction: i8,
    pub on: bool,
    pub live_tool: bool,
    pub live_tool_axial: bool,
    pub live_tool_max_rpm: f64,
}

impl SpindleState {
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            format!("SPINDLE {}", self.index)
        } else {
            self.name.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeedState {
    /// Programmed feed rate: the F word, converted from the program's G20/G21
    /// units to the machine's linear units per minute. `feed_override` is the
    /// separate override factor; the effective rate is this value scaled by it.
    pub feed: f64,
    pub feed_override: f64,
    pub rapid_override: f64,
    pub spindle_override: f64,
    pub units: String,
    pub feed_mode: String,
    pub distance_mode: String,
    pub feed_override_enabled: bool,
    pub spindle_override_enabled: bool,
    pub adaptive_feed: bool,
}

impl Default for FeedState {
    fn default() -> Self {
        Self {
            feed: 0.0,
            feed_override: 1.0,
            rapid_override: 1.0,
            spindle_override: 1.0,
            units: "mm".into(),
            feed_mode: "G94".into(),
            distance_mode: "G90".into(),
            feed_override_enabled: true,
            spindle_override_enabled: true,
            adaptive_feed: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramState {
    pub path: Option<PathBuf>,
    pub display_name: String,
    pub revision: u64,
    /// Loaded program text. Arc so 20 Hz snapshots are cheap.
    pub content: Option<Arc<String>>,
    pub line_count: usize,
    pub current_line: usize,
    /// Line motion is executing. Lags `current_line`, which the interpreter
    /// reads ahead by the queue length, so this is the line the tool is cutting.
    pub motion_line: usize,
    /// Interpreter call depth: above zero while a subroutine runs. The
    /// controller then reports line numbers of the subroutine's file and does
    /// not publish that file's name, so `current_line` and `motion_line` keep
    /// the program's own line and the reported one lands in `sub_line`.
    pub call_level: usize,
    /// The line the controller reports while inside a subroutine (0 otherwise).
    pub sub_line: usize,
    pub next_line: Option<String>,
    pub current_block: String,
    pub modal: Vec<(String, String)>,
    pub running: bool,
    pub paused: bool,
    pub dirty: bool,
    pub syntax_error: Option<SyntaxIssue>,
    pub progress: f32,
    pub loaded_at_ms: u64,
}

impl ProgramState {
    /// The line to highlight: the one motion is executing while a program runs,
    /// otherwise the interpreter's line.
    pub fn executing_line(&self) -> usize {
        if self.motion_line > 0 {
            self.motion_line
        } else {
            self.current_line
        }
    }

    /// The line to mark in the toolpath, but only while the program is active.
    /// An idle controller keeps its last motion_line, which can be a later G1
    /// and must not override the operator's selected G0 line in the graph.
    pub fn highlight_line(&self) -> Option<usize> {
        (self.running || self.paused).then(|| self.executing_line())
    }

    /// The last line that carries a command: a closing `%` and trailing blank
    /// lines are not part of the program, so "the interpreter reached the end"
    /// must not depend on how many of them the file happens to end with.
    pub fn last_command_line(&self) -> usize {
        match &self.content {
            Some(text) => text
                .lines()
                .enumerate()
                .filter(|(_, line)| {
                    let trimmed = line.trim();
                    !trimmed.is_empty() && trimmed != "%"
                })
                .last()
                .map_or(0, |(index, _)| index + 1),
            // No text on hand: the controller's line count is all there is.
            None => self.line_count,
        }
    }

    /// Everything after `line` is motion-free: `M2`/`M30`, spindle and coolant
    /// shutdown, comments, blank lines, the closing `%`.
    ///
    /// The controller reports `current_line` as the last block that carried
    /// motion, not the line of the `M2` that ends the file, so a finished
    /// program looks like it stopped one or more lines short. Asking whether
    /// anything left can still move the machine is what tells "finished" from
    /// "stopped here".
    pub fn tail_is_motionless(&self, line: usize) -> bool {
        match &self.content {
            Some(text) => text.lines().skip(line).all(|line| !carries_motion(line)),
            // Without the text the controller's own count is the only evidence.
            None => line > 0 && line >= self.line_count,
        }
    }

    /// The last line whose motion is complete: the REMAINING view drops every
    /// segment at or before it.
    ///
    /// Strictly before the executing line, not at it: the block the tool is
    /// cutting stays drawn until the next one starts, which is what "the
    /// completed command disappears" means. A program that ran to its last
    /// line has eaten the whole path; a reset or a new program brings it back.
    pub fn consumed_through(&self) -> Option<usize> {
        if let Some(line) = self.highlight_line() {
            return Some(line.saturating_sub(1));
        }
        // A finished program keeps its path on screen. Eaten is what the tool
        // has cut *while cutting*; clearing the view at the end of every run
        // left the operator looking at an empty box exactly when the part is
        // finished and the shape matters most. The old expression is kept: the
        // interpreter's line only reaches `line_count` when it reports the last
        // block, and keying this on the "motionless tail" ate whole programs.
        (self.line_count > 0 && self.current_line >= self.line_count).then_some(usize::MAX)
    }
}

/// Whether a block can move an axis: an axis word outside a comment.
///
/// Only motion words count. `G`/`M`/`T`/`S`/`F`/`N` lines (`M5`, `M9`, `M30`)
/// end a program without moving anything, which is exactly what a finished run
/// leaves behind.
fn carries_motion(block: &str) -> bool {
    const AXIS_WORDS: [char; 9] = ['X', 'Y', 'Z', 'A', 'B', 'C', 'U', 'V', 'W'];
    let mut in_comment = false;
    let mut previous = '\0';
    for character in block.chars() {
        if in_comment {
            if character == ')' {
                in_comment = false;
            }
            continue;
        }
        match character {
            '(' => in_comment = true,
            ';' => break,
            _ => {
                let upper = character.to_ascii_uppercase();
                // A letter that starts a word, not one inside a word: `G54` has
                // no axis, `X0.000` does.
                if AXIS_WORDS.contains(&upper) && !previous.is_ascii_alphabetic() {
                    return true;
                }
            }
        }
        previous = character;
    }
    false
}

impl Default for ProgramState {
    fn default() -> Self {
        Self {
            path: None,
            display_name: String::new(),
            revision: 0,
            content: None,
            line_count: 0,
            current_line: 0,
            motion_line: 0,
            call_level: 0,
            sub_line: 0,
            next_line: None,
            current_block: String::new(),
            modal: Vec::new(),
            running: false,
            paused: false,
            dirty: false,
            syntax_error: None,
            progress: 0.0,
            loaded_at_ms: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyntaxIssue {
    pub line: usize,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolChangeStatus {
    Idle,
    Issuing,
    ManualPrompt,
    Complete,
    Fault,
}

impl ToolChangeStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Issuing => "ISSUING",
            Self::ManualPrompt => "MANUAL CHANGE",
            Self::Complete => "COMPLETE",
            Self::Fault => "FAULT",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolChangeToken(pub u64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolChangeState {
    pub status: ToolChangeStatus,
    pub current_tool: u16,
    pub prepared_tool: u16,
    pub target_tool: Option<u16>,
    pub message: String,
    pub token: Option<ToolChangeToken>,
    pub confirm_available: bool,
    /// The operator confirmed; the request is still up, so the machine is
    /// catching up. The prompt stays until the HAL request drops.
    pub confirmed: bool,
    /// The tool the backend is putting back in the spindle (`M61`) because the
    /// last session left it there and LinuxCNC booted with an empty one. The
    /// status line shows it so T0 is not read as "empty spindle" while the
    /// restore waits for power, homing or PROTECT. `None` once it lands, is
    /// written off, or there was nothing to restore.
    pub restore_pending: Option<u16>,
}

impl Default for ToolChangeState {
    fn default() -> Self {
        Self {
            status: ToolChangeStatus::Idle,
            current_tool: 0,
            prepared_tool: 0,
            target_tool: None,
            message: String::new(),
            token: None,
            confirm_available: false,
            confirmed: false,
            restore_pending: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbeResult {
    pub routine: String,
    pub measured: AxisMap<f64>,
    pub error: Option<f64>,
    pub wcs: String,
    pub mode: String,
    pub timestamp_ms: u64,
    pub values: Vec<f64>,
    /// Which `#1001`–`#1012` result layout the routine wrote, so the UI labels the
    /// slots by meaning instead of assuming X/Y/Z positions.
    #[serde(default)]
    pub family: crate::probe::ResultFamily,
    /// Stable catalogue id; never infer Apply behavior from the display name.
    #[serde(default)]
    pub operation: String,
    /// Result parameters actually updated during this run.
    #[serde(default)]
    pub updated: Vec<u16>,
    /// Raw source WCS offsets captured before the run.
    #[serde(default)]
    pub source_offsets: AxisMap<f64>,
    /// Captured start/corner values needed by angle Apply (simulation and
    /// diagnostics; LinuxCNC evaluates the matching controller-side context).
    #[serde(default)]
    pub auxiliary: std::collections::BTreeMap<String, f64>,
    /// Rotation to apply, present only when it was requested at run time.
    #[serde(default)]
    pub rotation: Option<f64>,
    /// The values are already live: a DIRECT write or a verified explicit Apply.
    #[serde(default)]
    pub applied: bool,
}

impl ProbeResult {
    #[allow(clippy::too_many_arguments)]
    pub fn from_operation(
        operation: &crate::probe::ProbeOperation,
        results: &crate::probe::ParameterResults,
        source_offsets: AxisMap<f64>,
        wcs: String,
        mode: String,
        updated: Vec<u16>,
        auxiliary: std::collections::BTreeMap<String, f64>,
        rotation: Option<f64>,
        applied: bool,
    ) -> Self {
        Self {
            routine: operation.name.into(),
            measured: AxisMap::from_entries(results.work_positions(operation, &auxiliary)),
            error: None,
            wcs,
            mode,
            timestamp_ms: now_ms(),
            values: results.values.to_vec(),
            family: operation.result_family(),
            operation: operation.id.into(),
            updated,
            source_offsets,
            auxiliary,
            rotation,
            applied,
        }
    }

    pub fn has_parameter(&self, parameter: u16) -> bool {
        self.updated.contains(&parameter)
    }

    pub fn value(&self, parameter: u16) -> Option<f64> {
        if !self.has_parameter(parameter) || !(1001..=1012).contains(&parameter) {
            return None;
        }
        self.values.get((parameter - 1001) as usize).copied()
    }

    pub fn apply_error(&self, active_index: Option<u8>) -> Result<(), String> {
        if self.applied {
            return Err("this result was already applied".into());
        }
        let operation = crate::probe::operation(&self.operation)
            .ok_or_else(|| "probe result has no valid originating operation".to_string())?;
        let terms = operation.apply_terms();
        if terms.is_empty() {
            return Err(format!(
                "{} has no work-offset Apply action",
                operation.name
            ));
        }
        let index = active_index.ok_or_else(|| "no active work offset".to_string())?;
        let active = wcs_name(index);
        if self.wcs != active {
            return Err(format!(
                "result belongs to {}; re-probe in {active} before Apply",
                self.wcs
            ));
        }
        for term in terms {
            let required: &[u16] = match term.source {
                crate::probe::ApplySource::Slot(parameter) => &[parameter],
                crate::probe::ApplySource::SlotMinusDelta(parameter)
                | crate::probe::ApplySource::SlotPlusDelta(parameter) => &[parameter, 1011],
                _ => &[],
            };
            for parameter in required {
                if !self.has_parameter(*parameter) {
                    return Err(format!(
                        "result is missing required parameter #{parameter}; re-run the probe"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProbeState {
    pub enabled: bool,
    pub tool_number: u16,
    pub selected_wcs: String,
    pub calibration_offset: Option<f64>,
    pub calibration_diameter: Option<f64>,
    /// Live G38 probe input, when reported by the controller.
    #[serde(default)]
    pub input_tripped: Option<bool>,
    pub last_result: Option<ProbeResult>,
    pub history: VecDeque<ProbeResult>,
    pub running: bool,
    pub error: Option<String>,
    pub last_routine: Option<String>,
}

impl Default for ProbeState {
    fn default() -> Self {
        Self {
            enabled: true,
            tool_number: 99,
            selected_wcs: "G54".into(),
            calibration_offset: None,
            calibration_diameter: None,
            input_tripped: None,
            last_result: None,
            history: VecDeque::new(),
            running: false,
            error: None,
            last_routine: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct AtcState {
    pub pockets: u16,
    pub current_pocket: Option<u16>,
    pub prepared_pocket: Option<u16>,
    pub clamped: Option<bool>,
    pub indexing: bool,
    pub station: Option<u16>,
    pub live_tool_rpm: Option<f64>,
    pub live_tool_direction: i8,
    pub live_tool_axial: Option<bool>,
    pub fault: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendantState {
    pub enabled: bool,
    pub connected: bool,
    pub jog_only: bool,
    pub jog_enable: bool,
    pub active_axis: Option<String>,
    pub handwheel_scale: Option<f64>,
    pub step_mode: Option<String>,
    pub ignored_functions: Vec<String>,
}

impl Default for PendantState {
    fn default() -> Self {
        Self {
            enabled: true,
            connected: false,
            jog_only: true,
            jog_enable: false,
            active_axis: None,
            handwheel_scale: None,
            step_mode: None,
            ignored_functions: vec![
                "mode".into(),
                "cycle".into(),
                "spindle".into(),
                "coolant".into(),
                "overrides".into(),
                "program".into(),
                "macro".into(),
                "probe".into(),
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelLinkStats {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub crc_errors: u64,
    pub timeouts: u64,
    pub reconnects: u64,
    pub last_rx_age_ms: Option<u64>,
    pub cycle_time_ms: f64,
    pub port: String,
    pub baud: u32,
    pub available: bool,
}

impl Default for PanelLinkStats {
    fn default() -> Self {
        Self {
            rx_bytes: 0,
            tx_bytes: 0,
            crc_errors: 0,
            timeouts: 0,
            reconnects: 0,
            last_rx_age_ms: None,
            cycle_time_ms: 0.0,
            port: String::new(),
            baud: 115200,
            available: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelCapabilities {
    pub buttons: usize,
    pub leds: usize,
    pub displays: usize,
    pub has_status_display: bool,
    pub mode_encoding: String,
    pub override_encoding: String,
    pub pendant_supported: bool,
    pub transport: String,
}

impl Default for PanelCapabilities {
    fn default() -> Self {
        Self {
            buttons: 46,
            leds: 56,
            displays: 3,
            has_status_display: true,
            mode_encoding: "one_hot_steady".into(),
            override_encoding: "analog_steady".into(),
            pendant_supported: true,
            transport: "rs485".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JogState {
    pub mode: String,
    pub active_axis: Option<String>,
    pub speed: f64,
    pub rapid: bool,
    pub increment: Option<f64>,
    pub remaining_step: Option<f64>,
    pub handwheel_scale: Option<f64>,
}

impl Default for JogState {
    fn default() -> Self {
        Self {
            mode: "JOG".into(),
            active_axis: None,
            speed: 0.0,
            rapid: false,
            increment: None,
            remaining_step: None,
            handwheel_scale: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PanelSnapshot {
    pub connected: bool,
    pub communication_error: bool,
    pub mode: PanelModeValidity,
    pub feed_override: f64,
    pub rapid_override: f64,
    pub spindle_override: f64,
    pub program_protect: bool,
    /// False when the protect input could not be trusted; callers must fail closed.
    pub program_protect_known: bool,
    pub estop: bool,
    /// Simulation panel probe-contact state; real panels leave this false.
    #[serde(default)]
    pub probe: bool,
    /// The panel's RAPID key, held for faster continuous jog.
    #[serde(default)]
    pub rapid: bool,
    pub current_tool: u16,
    pub next_tool: u16,
    pub buttons: u64,
    pub leds: u64,
    pub sseg_tool: i32,
    pub sseg_next_tool: i32,
    pub sseg_status: i32,
    /// Panel home/proghome outputs for HAL wiring and diagnostics.
    pub home: [bool; 4],
    pub proghome: [bool; 4],
    pub step: bool,
    pub jog: JogState,
    pub link: PanelLinkStats,
    pub capabilities: PanelCapabilities,
    pub pendant: PendantState,
    pub snapshot_age_ms: u64,
    /// Simulation panel power state; real panels derive this from HAL status.
    pub power_on: Option<bool>,
    /// One-shot: the panel E-stop was just released and the controller should
    /// leave E-stop. Kept separate from `power_on` so releasing the mushroom
    /// clears the latch without powering the machine back on.
    #[serde(default)]
    pub estop_reset_pulse: bool,
    /// Momentary POWER ON key edge (simulation panels).
    #[serde(default)]
    pub power_on_pulse: bool,
    /// Momentary POWER OFF key edge (simulation panels).
    #[serde(default)]
    pub power_off_pulse: bool,
}

/// Bit positions in [`PanelSnapshot::buttons`], as the panel's serial frame
/// numbers them. The panel driver publishes the whole word, so the HMI reads a
/// key by its bit rather than through a pin of its own.
pub mod panel_button {
    /// The key that used to reach `halui.program.run` from HAL directly.
    pub const CYCLE_START: u32 = 14;
    /// Cycle stop: feed hold, or the alarm's acknowledge while a fault stands.
    pub const CYCLE_STOP: u32 = 15;
}

impl PanelSnapshot {
    /// Whether the panel's key at `bit` is down right now.
    pub fn button(&self, bit: u32) -> bool {
        self.buttons & (1u64 << bit) != 0
    }

    /// Program protect is a safety input: unknown or stale means locked.
    pub fn protect_effective(&self) -> bool {
        !self.program_protect_known || self.program_protect
    }

    /// Panel offline also blocks machine-modifying UI actions.
    pub fn ui_actions_blocked(&self) -> bool {
        !self.connected
    }
}

/// Display state driven from the controller/HMI into the panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PanelDisplay {
    pub leds: u64,
    pub sseg_tool: i32,
    pub sseg_next_tool: i32,
    /// `linc.status-display`: 54…59 or -1 for `--`.
    pub sseg_status: i32,
    pub vel: [f64; 3],
    /// Any axis homing; individual home outputs are inhibited while true.
    pub homing: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct HalOutputs {
    pub hmi_alive: bool,
    pub tool_change_confirm: bool,
    pub status_display: Option<i32>,
    /// Increments whenever the backend wants one `tool-change-confirm` pulse.
    pub tool_change_confirm_seq: u64,
    /// Jog selections the HMI owns. They live here rather than in `panel`
    /// because `panel` is rebuilt from the panel service on every poll, which
    /// would reset them; the bridge carries these across polls.
    pub jog_increment: Option<f64>,
    pub jog_speed: Option<f64>,
    pub heartbeat_seq: u64,
    /// `linc.machine-off`: the level the backend last published for a latched
    /// probe trip. True while the trip stands, false once it is reset.
    pub machine_off: bool,
    /// `linc.net-safe`: the level the backend last published for the external
    /// link interlock. True while motion is allowed; true as well on a profile
    /// that does not supervise the link.
    #[serde(default)]
    pub net_safe: bool,
    /// `linc.program-ok`: the level the HMI last published for the program
    /// interlock. True only while the interpreter holds the program on screen
    /// and that program holds no syntax fault.
    #[serde(default)]
    pub program_ok: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlarmSeverity {
    Info,
    Warning,
    Error,
    Critical,
}

impl AlarmSeverity {
    /// A fault the operator must act on, as opposed to an informational
    /// message. Used by the Diagnostics alarm/message split.
    pub fn is_alarm(self) -> bool {
        matches!(self, Self::Warning | Self::Error | Self::Critical)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARN",
            Self::Error => "ERROR",
            Self::Critical => "CRIT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AlarmSource {
    Panel,
    Program,
    Probe,
    Tool,
    Hal,
    Nml,
    Motion,
    Io,
    Ui,
    System,
}

impl AlarmSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Panel => "PANEL",
            Self::Program => "PROGRAM",
            Self::Probe => "PROBE",
            Self::Tool => "TOOL",
            Self::Hal => "HAL",
            Self::Nml => "NML",
            Self::Motion => "MOTION",
            Self::Io => "I/O",
            Self::Ui => "UI",
            Self::System => "SYSTEM",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    pub id: u64,
    pub timestamp_ms: u64,
    pub severity: AlarmSeverity,
    pub source: AlarmSource,
    pub code: String,
    pub message: String,
    pub acknowledged: bool,
}

impl Alarm {
    pub fn new(
        id: u64,
        severity: AlarmSeverity,
        source: AlarmSource,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id,
            timestamp_ms: now_ms(),
            severity,
            source,
            code: code.into(),
            message: message.into(),
            acknowledged: false,
        }
    }
}

/// One sampled point of the live trail: where the tool tip was and whether the
/// move that reached it was a rapid.
///
/// The flag is what lets the graph draw a rapid dotted and a cut solid, the way
/// the preview's own segments are drawn. It is per point — the move *ending* at
/// the point — so a trail is a list of points plus the kind of each hop, with no
/// second parallel list to keep in step.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrailPoint {
    /// Tool tip in machine coordinates, matching the preview and the tool marker.
    pub position: [f64; 3],
    /// The move that reached this point was a rapid (G0); false for a cut.
    pub rapid: bool,
}

impl TrailPoint {
    pub fn new(position: [f64; 3], rapid: bool) -> Self {
        Self { position, rapid }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapshotMeta {
    pub sequence: u64,
    pub captured_at_ms: u64,
    pub age_ms: u64,
    pub stale: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MachineSnapshot {
    pub meta: SnapshotMeta,
    pub variant: MachineVariant,
    pub machine_name: String,
    pub simulated: bool,
    /// Cabinet machine-on switch, `linc.machine-on`. `None` when the pin is
    /// absent (simulation, or a build without the HAL reader), which is
    /// treated as allowed: recovery is disabled, not blocked, by evidence it
    /// cannot see.
    #[serde(default)]
    pub cabinet_on: Option<bool>,
    /// Servo drive alarm, `linc.servo-alarm`: the drives' ready contact, TRUE
    /// while every drive is powered and healthy. It reads FALSE with the machine
    /// off as well, so it only means a fault in the company of
    /// [`Self::cabinet_on`]; `None` when the pin is absent, which fails closed the
    /// same way `cabinet_on` does.
    #[serde(default)]
    pub servo_alarm: Option<bool>,
    /// The E-stop chain, straight from the switch. See `servo_alarm`.
    pub estop_chain: Option<bool>,
    pub task: TaskState,
    /// The move being executed, for the two questions the display asks of it:
    /// whether the following error means anything, and whether to step back.
    #[serde(default)]
    pub motion_kind: MotionKind,
    pub machine: MachineState,
    /// The controller's limits override is active: jogging is allowed off a
    /// limit switch, which is the only way out once a machine is sitting on one.
    #[serde(default)]
    pub limits_overridden: bool,
    pub positions: Positions,
    pub offsets: WorkOffsetSet,
    pub tool_table: ToolTableState,
    /// Optional Loobric tool-table sync; `None` when the profile disables it.
    #[serde(default)]
    pub loobric: Option<LoobricStatus>,
    /// Optional external-link supervisor; `None` when the profile disables it.
    #[serde(default)]
    pub network: Option<NetworkStatus>,
    pub spindles: Vec<SpindleState>,
    pub feed: FeedState,
    pub program: ProgramState,
    pub tool_change: ToolChangeState,
    pub probe: ProbeState,
    pub atc: Option<AtcState>,
    pub pendant: PendantState,
    pub panel: PanelSnapshot,
    pub hal: HalOutputs,
    pub alarms: VecDeque<Alarm>,
    /// A LinuxCNC probe trip latched by the HMI. It stays set until the
    /// operator performs the controller reset; it never expires.
    #[serde(default)]
    pub probe_trip: Option<ProbeTripFault>,
    /// Live tool-tip trail in machine coordinates, oldest first, each point
    /// carrying the kind of move that reached it.
    pub live_trail: Arc<Vec<TrailPoint>>,
    /// Actual tool tip in machine coordinates, if known.
    pub tool_tip: Option<[f64; 3]>,
    /// The LinuxCNC bridge's own health; `None` for the simulator backend.
    #[serde(default)]
    pub bridge: Option<crate::diag::BridgeInfo>,
}

impl MachineSnapshot {
    /// The tripped hard side of `axis`, if any.
    pub fn limit_tripped(&self, axis: &str) -> Option<LimitSide> {
        self.machine
            .limits
            .get(axis)
            .and_then(|limit| limit.hard_side())
    }

    /// Every axis sitting on a hard limit, in axis order.
    pub fn tripped_axes(&self) -> Vec<(String, LimitSide)> {
        self.machine
            .limits
            .iter()
            .filter_map(|(axis, limit)| limit.hard_side().map(|side| (axis.to_string(), side)))
            .collect()
    }

    /// Any joint's limits override is armed.
    pub fn any_limit_overridden(&self) -> bool {
        self.machine.overridden.iter().any(|(_, on)| *on)
    }

    pub fn empty(variant: MachineVariant) -> Self {
        Self {
            limits_overridden: false,
            meta: SnapshotMeta::default(),
            variant,
            machine_name: String::new(),
            simulated: false,
            cabinet_on: None,
            servo_alarm: None,
            estop_chain: None,
            task: TaskState::default(),
            motion_kind: MotionKind::None,
            machine: MachineState::default(),
            positions: Positions::default(),
            offsets: WorkOffsetSet::default(),
            tool_table: ToolTableState::default(),
            loobric: None,
            network: None,
            spindles: Vec::new(),
            feed: FeedState::default(),
            program: ProgramState::default(),
            tool_change: ToolChangeState::default(),
            probe: ProbeState::default(),
            atc: None,
            pendant: PendantState::default(),
            panel: PanelSnapshot::default(),
            hal: HalOutputs::default(),
            alarms: VecDeque::new(),
            probe_trip: None,
            live_trail: Arc::new(Vec::new()),
            tool_tip: None,
            bridge: None,
        }
    }

    /// A machine-modifying UI action requires a live panel and valid mode.
    pub fn can_modify_machine(&self) -> bool {
        self.panel.connected && !self.panel.communication_error && self.panel.mode.is_valid()
    }

    /// Program/offset/tool writes require idle, machine on, and no protect.
    pub fn writes_allowed(&self) -> bool {
        self.probe_trip.is_none()
            && self.task.power == MachinePower::On
            && self.task.interp == InterpState::Idle
            && !self.task.running
            && !self.panel.protect_effective()
            && self.can_modify_machine()
    }

    /// True while a LinuxCNC probe trip is latched. The move already stopped in
    /// the controller; every motion/MDI write fails closed until the operator's
    /// reset clears the fault.
    pub fn probe_trip_active(&self) -> bool {
        self.probe_trip.is_some()
    }

    /// Did the latched probe trip switch the machine off? True while the
    /// `linc.machine-off` level stands, i.e. for every trip except the one
    /// raised with the program paused and nothing moving.
    pub fn probe_trip_switched_machine_off(&self) -> bool {
        self.probe_trip
            .as_ref()
            .is_some_and(ProbeTripFault::switches_machine_off)
    }

    pub fn program_editing_allowed(&self) -> bool {
        self.task.interp == InterpState::Idle
            && !self.task.running
            && !self.panel.protect_effective()
            && self.panel.connected
            && self.panel.mode.mode() == Some(PanelMode::Edit)
    }

    pub fn program_viewing_allowed(&self) -> bool {
        true
    }

    pub fn mdi_allowed(&self) -> bool {
        !self.probe_trip_active()
            && self.panel.connected
            && !self.panel.communication_error
            && self.panel.mode.mode() == Some(PanelMode::Mdi)
            && self.task.power == MachinePower::On
            && self.task.interp == InterpState::Idle
            && !self.task.running
            && self.machine.homed.iter().all(|(_, homed)| *homed)
            && !self.machine.homed.is_empty()
    }

    /// Probe/tool-change issue uses Probe Basic `issue_mdi` preconditions.
    pub fn issue_allowed(&self) -> Result<(), String> {
        if self.probe_trip_active() {
            return Err("probe tripped; reset the controller before issuing commands".into());
        }
        if !self.panel.connected || self.panel.communication_error {
            return Err("panel link is not available".into());
        }
        if !self.panel.mode.is_valid() {
            return Err("panel mode is invalid; failing closed".into());
        }
        if self.task.power != MachinePower::On {
            return Err("machine is not ON".into());
        }
        if self.task.interp != InterpState::Idle || self.task.running {
            return Err("interpreter is not idle".into());
        }
        if self.program.running {
            return Err("a program is running".into());
        }
        if self.machine.homed.is_empty() || !self.machine.homed.iter().all(|(_, homed)| *homed) {
            return Err("not all axes are homed".into());
        }
        Ok(())
    }

    pub fn active_wcs(&self) -> Option<u8> {
        self.offsets
            .active_index
            .filter(|index| (1..=9).contains(index))
    }

    /// Two-digit panel status. Unknown never guesses: a stale snapshot or an
    /// offline panel reports `--` rather than the last known value.
    pub fn status_display_value(&self, source: StatusSource) -> Option<i32> {
        if self.meta.stale || !self.panel.connected || self.panel.communication_error {
            return None;
        }
        match source {
            StatusSource::Wcs => self
                .active_wcs()
                // The display has two digits and the contract is 54..=59;
                // G59.1..G59.3 have no two-digit name, so they show `--`
                // rather than the wrong system.
                .filter(|index| (1..=6).contains(index))
                .map(|index| 53 + index as i32),
            StatusSource::SpindleLoad => self
                .spindles
                .first()
                .and_then(|spindle| spindle.load)
                .map(|load| load.round().clamp(0.0, 99.0) as i32),
            StatusSource::Units => match self.feed.units.to_ascii_lowercase().as_str() {
                "mm" | "metric" => Some(1),
                "inch" | "in" | "imperial" => Some(2),
                _ => None,
            },
        }
    }

    pub fn alarm_count(&self) -> usize {
        self.alarms
            .iter()
            .filter(|alarm| {
                matches!(
                    alarm.severity,
                    AlarmSeverity::Error | AlarmSeverity::Critical
                )
            })
            .count()
    }

    pub fn message_count(&self) -> usize {
        self.alarms
            .iter()
            .filter(|alarm| matches!(alarm.severity, AlarmSeverity::Info | AlarmSeverity::Warning))
            .count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusSource {
    Wcs,
    SpindleLoad,
    Units,
}

impl StatusSource {
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "wcs" => Some(Self::Wcs),
            "spindle_load" | "spindle-load" => Some(Self::SpindleLoad),
            "units" => Some(Self::Units),
            _ => None,
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn format_clock(timestamp_ms: u64) -> String {
    #[cfg(unix)]
    {
        let seconds = (timestamp_ms / 1000) as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::localtime_r(&seconds, &mut tm) };
        if !result.is_null() {
            return format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
        }
    }
    let seconds = (timestamp_ms / 1000) % 86_400;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

pub fn format_elapsed(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else {
        format!("{}m {:02}s", ms / 60_000, (ms / 1000) % 60)
    }
}

#[cfg(test)]
mod motion_kind_tests {
    use super::*;

    /// The motion kind decides both behaviours: which samples the numbers keep,
    /// and whether the picture steps back.
    #[test]
    fn the_motion_kind_says_which_moves_cut_and_which_are_rapids() {
        assert!(MotionKind::Feed.is_cutting() && MotionKind::ArcFeed.is_cutting());
        assert!(!MotionKind::Traverse.is_cutting());
        assert!(!MotionKind::Probing.is_cutting());
        assert!(MotionKind::Traverse.is_rapid());
        assert!(!MotionKind::Feed.is_rapid());
        // LinuxCNC's codes: motion_types.h.
        assert_eq!(MotionKind::from_linuxcnc(0), MotionKind::None);
        assert_eq!(MotionKind::from_linuxcnc(1), MotionKind::Traverse);
        assert_eq!(MotionKind::from_linuxcnc(2), MotionKind::Feed);
        assert_eq!(MotionKind::from_linuxcnc(3), MotionKind::ArcFeed);
        assert_eq!(MotionKind::from_linuxcnc(99), MotionKind::None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tripped_axes_reads_only_hard_limits_in_axis_order() {
        let mut snapshot = MachineSnapshot::empty(MachineVariant::Mill);
        snapshot.machine.limits.insert(
            "X",
            LimitState {
                max_hard: true,
                ..Default::default()
            },
        );
        snapshot.machine.limits.insert(
            "Y",
            LimitState {
                min_soft: true,
                ..Default::default()
            },
        );
        snapshot.machine.limits.insert(
            "Z",
            LimitState {
                min_hard: true,
                max_soft: true,
                ..Default::default()
            },
        );
        assert_eq!(snapshot.limit_tripped("X"), Some(LimitSide::Max));
        assert_eq!(
            snapshot.limit_tripped("Y"),
            None,
            "soft limits are not trips"
        );
        assert_eq!(
            snapshot.tripped_axes(),
            vec![
                ("X".to_string(), LimitSide::Max),
                ("Z".to_string(), LimitSide::Min)
            ]
        );
        let labels = snapshot.machine.limit_labels();
        assert_eq!(labels, vec!["X+", "Y MIN", "Z-", "Z MAX"]);
    }

    #[test]
    fn both_hard_bits_on_one_joint_report_the_minimum_side() {
        let limit = LimitState {
            min_hard: true,
            max_hard: true,
            ..Default::default()
        };
        assert_eq!(limit.hard_side(), Some(LimitSide::Min));
    }

    #[test]
    fn protect_fails_closed_when_unknown() {
        let panel = PanelSnapshot {
            program_protect: false,
            program_protect_known: false,
            ..Default::default()
        };
        assert!(panel.protect_effective());
    }

    #[test]
    fn one_hot_mode_invalid_lists_active_inputs() {
        let validity = PanelModeValidity::Invalid(vec![PanelMode::Auto, PanelMode::Mdi]);
        assert_eq!(validity.mode(), None);
        assert_eq!(validity.label(), "UNKNOWN");
    }

    #[test]
    fn issue_fails_closed_with_invalid_panel_mode() {
        let mut snapshot = MachineSnapshot::empty(MachineVariant::Mill);
        snapshot.panel.connected = true;
        snapshot.panel.mode = PanelModeValidity::Invalid(vec![PanelMode::Auto, PanelMode::Mdi]);
        snapshot.task.power = MachinePower::On;
        snapshot.task.interp = InterpState::Idle;
        snapshot.machine.homed.insert("X", true);
        assert!(snapshot.issue_allowed().is_err());
        snapshot.panel.mode = PanelModeValidity::Valid(PanelMode::Auto);
        assert!(snapshot.issue_allowed().is_ok());
    }

    #[test]
    fn probe_trip_fails_closed_for_mdi_and_writes() {
        use crate::faults::{ProbeTripFault, ProbeTripKind};

        let mut snapshot = MachineSnapshot::empty(MachineVariant::Mill);
        snapshot.panel.connected = true;
        snapshot.panel.mode = PanelModeValidity::Valid(PanelMode::Mdi);
        snapshot.panel.program_protect = false;
        snapshot.panel.program_protect_known = true;
        snapshot.task.power = MachinePower::On;
        snapshot.task.interp = InterpState::Idle;
        snapshot.machine.homed.insert("X", true);
        assert!(snapshot.issue_allowed().is_ok());
        assert!(snapshot.mdi_allowed());
        assert!(snapshot.writes_allowed());

        snapshot.probe_trip = Some(ProbeTripFault::new(
            ProbeTripKind::CoordinateJog,
            ProbeTripKind::CoordinateJog.message(),
            1,
        ));
        assert!(snapshot.probe_trip_active());
        assert!(snapshot.issue_allowed().is_err());
        assert!(!snapshot.mdi_allowed());
        assert!(!snapshot.writes_allowed());
    }

    #[test]
    fn wcs_status_maps_54_to_59_and_never_guesses() {
        let mut snapshot = MachineSnapshot::empty(MachineVariant::Mill);
        // The two-digit display requires a live, fresh panel: a stale snapshot
        // or an offline panel reports `--` instead of the last work offset.
        snapshot.panel.connected = true;
        snapshot.panel.communication_error = false;
        snapshot.meta.stale = false;
        snapshot.offsets.active_index = Some(1);
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), Some(54));
        snapshot.offsets.active_index = Some(6);
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), Some(59));
        snapshot.offsets.active_index = Some(7);
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), None);
        snapshot.offsets.active_index = None;
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), None);

        // A stale or offline panel must never keep showing the last offset.
        snapshot.offsets.active_index = Some(1);
        snapshot.meta.stale = true;
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), None);
        snapshot.meta.stale = false;
        snapshot.panel.connected = false;
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), None);
        snapshot.panel.connected = true;
        snapshot.panel.communication_error = true;
        assert_eq!(snapshot.status_display_value(StatusSource::Wcs), None);
    }

    #[test]
    fn axis_map_preserves_ini_order() {
        let map = AxisMap::from_entries([("Z".to_string(), 1), ("X".to_string(), 2)]);
        assert_eq!(map.keys().collect::<Vec<_>>(), vec!["Z", "X"]);
    }

    #[test]
    fn executing_line_prefers_motion_over_the_interpreter_read_ahead() {
        let mut program = ProgramState::default();
        assert_eq!(program.executing_line(), 0);
        program.current_line = 11;
        assert_eq!(program.executing_line(), 11);
        // The interpreter has read to the end while motion is still on line 3.
        program.motion_line = 3;
        assert_eq!(program.executing_line(), 3);
        program.motion_line = 0;
        assert_eq!(program.executing_line(), 11);

        // The graph only marks a line while the program is active: an idle
        // controller keeps its last motion_line, which must not override the
        // G0 line the operator selected.
        program.motion_line = 22;
        assert_eq!(program.highlight_line(), None);
        program.running = true;
        assert_eq!(program.highlight_line(), Some(22));
        program.running = false;
        program.paused = true;
        assert_eq!(program.highlight_line(), Some(22));
    }

    /// The REMAINING view eats the path behind the tool. The unit is the block:
    /// every line
    /// before the one being cut is gone, the one being cut stays drawn until the
    /// next one starts, and a program that ran out eats the rest of the path.
    #[test]
    fn remaining_consumes_every_block_the_interpreter_has_left_behind() {
        let mut program = ProgramState::default();
        assert_eq!(
            program.consumed_through(),
            None,
            "no program, nothing eaten"
        );

        program.line_count = 4;
        program.current_line = 1;
        assert_eq!(
            program.consumed_through(),
            None,
            "a loaded program that has not run keeps its path"
        );

        program.running = true;
        program.current_line = 4;
        program.motion_line = 3;
        assert_eq!(
            program.consumed_through(),
            Some(2),
            "the block being cut is still drawn, the two before it are gone"
        );

        program.paused = true;
        assert_eq!(
            program.consumed_through(),
            Some(2),
            "a pause eats nothing further"
        );

        // Ran to the end: the whole path is behind the tool.
        program.running = false;
        program.paused = false;
        program.motion_line = 0;
        program.current_line = 4;
        assert_eq!(program.consumed_through(), Some(usize::MAX));

        // Esc rewinds the interpreter to the top, and the path comes back.
        program.current_line = 0;
        assert_eq!(program.consumed_through(), None);
    }

    #[test]
    fn a_program_ends_at_its_last_command_not_its_last_line() {
        let mut program = ProgramState::default();
        program.content = Some(std::sync::Arc::new("G0 X0\nG1 X10\nM2\n\n%\n".to_string()));
        program.line_count = 5;
        program.current_line = 2;
        assert_eq!(
            program.last_command_line(),
            3,
            "the blank line and the closing % are not commands"
        );
        assert_eq!(
            program.consumed_through(),
            None,
            "the interpreter stopped before M2"
        );
        assert!(
            program.tail_is_motionless(3),
            "M2 is the last command, so a run that stopped here reached the end"
        );
        assert_eq!(
            program.consumed_through(),
            None,
            "a finished run leaves the path on screen"
        );
    }

    #[test]
    fn a_finished_program_leaves_only_motionless_blocks_behind() {
        let mut program = ProgramState::default();
        program.content = Some(std::sync::Arc::new(
            "G0 Z1\nM5\nM9\n(clean up X10)\n; X10 staged\nM30\n%\n".to_string(),
        ));
        program.line_count = 7;
        // The controller reports the line of the last block that moved an axis.
        assert!(
            program.tail_is_motionless(1),
            "shutdown codes, comments and the closing % cannot move the machine"
        );
        assert!(
            !program.tail_is_motionless(0),
            "the G0 on line 1 still has to run"
        );
    }

    #[test]
    fn a_run_that_stopped_before_a_move_has_not_finished() {
        let mut program = ProgramState::default();
        program.content = Some(std::sync::Arc::new("G0 Z1\nG1 X10\nM30\n".to_string()));
        program.line_count = 3;
        assert!(!program.tail_is_motionless(1), "G1 X10 is still ahead");
        assert!(program.tail_is_motionless(2), "only M30 is left");
    }

    #[test]
    fn work_system_names_cover_all_nine() {
        assert_eq!(wcs_name(1), "G54");
        assert_eq!(wcs_name(6), "G59");
        assert_eq!(wcs_name(7), "G59.1");
        assert_eq!(wcs_name(8), "G59.2");
        assert_eq!(wcs_name(9), "G59.3");
        // Not a system: the name says so instead of inventing a G-code.
        assert_eq!(wcs_name(10), "WCS10");
    }
}
