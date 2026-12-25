#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockAction {
    Lock,
    Unlock,
}

impl LockAction {
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Lock => "door_lock",
            Self::Unlock => "door_unlock",
        }
    }

    pub fn locked(self) -> bool {
        matches!(self, Self::Lock)
    }

    pub fn from_locked(locked: Option<bool>) -> Self {
        if locked == Some(true) {
            Self::Unlock
        } else {
            Self::Lock
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClimateAction {
    Start,
    Stop,
}

impl ClimateAction {
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Start => "auto_conditioning_start",
            Self::Stop => "auto_conditioning_stop",
        }
    }

    pub fn climate_on(self) -> bool {
        matches!(self, Self::Start)
    }

    pub fn from_climate_on(climate_on: Option<bool>) -> Self {
        if climate_on == Some(true) {
            Self::Stop
        } else {
            Self::Start
        }
    }
}

/// Start or stop charging via Fleet `charge_start` / `charge_stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeAction {
    Start,
    Stop,
}

impl ChargeAction {
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Start => "charge_start",
            Self::Stop => "charge_stop",
        }
    }

    pub fn is_start(self) -> bool {
        matches!(self, Self::Start)
    }

    /// Optimistic `charging_state` after a successful command.
    pub fn resulting_charging_state(self) -> &'static str {
        match self {
            Self::Start => "Charging",
            Self::Stop => "Stopped",
        }
    }

    /// If currently charging, stop; otherwise start.
    pub fn from_charging_state(charging_state: Option<&str>) -> Self {
        if is_actively_charging(charging_state) {
            Self::Stop
        } else {
            Self::Start
        }
    }
}

pub fn is_actively_charging(charging_state: Option<&str>) -> bool {
    charging_state.is_some_and(|state| {
        state.eq_ignore_ascii_case("Charging") || state.eq_ignore_ascii_case("Starting")
    })
}

pub fn is_charge_complete_state(charging_state: Option<&str>) -> bool {
    charging_state.is_some_and(|state| state.eq_ignore_ascii_case("Complete"))
}

/// Vehicle rejected `charge_start` because this plug session is already complete.
///
/// Tesla often returns reason `complete` even when battery is below the charge limit
/// (e.g. after reaching the limit earlier, or after a small SOC drop while still plugged in).
pub fn is_charge_session_complete_reason(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    // Raw vehicle reason, VCP/HTTP wrappers, and our humanized status text.
    lower == "complete"
        || lower.ends_with(": complete")
        || lower.ends_with("reason: complete")
        || lower.contains("could not execute command: complete")
        || lower.contains("charge complete for this plug session")
}

pub fn charge_session_complete_message() -> String {
    "charge complete for this plug session — raise the limit (b) or unplug/replug, then try again"
        .into()
}

/// `set_charge_limit` rejected because the limit already has the requested value.
pub fn is_already_set_reason(message: &str) -> bool {
    vehicle_reason_is(message, "already_set")
}

/// Why `charge_start` was redundant — charging already underway or already requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeAlreadyActive {
    /// Vehicle reason `is_charging`.
    Charging,
    /// Vehicle reason `requested` (charge enable already requested).
    Requested,
}

impl ChargeAlreadyActive {
    pub fn status_message(self) -> &'static str {
        match self {
            Self::Charging => "Vehicle is already charging; verifying...",
            Self::Requested => "Charging is already requested; verifying...",
        }
    }
}

/// `charge_start` rejected because charging is already active or already requested.
///
/// Common after a limit nudge: raising the limit often starts (or queues) charging, so a
/// follow-up `charge_start` returns `is_charging` or `requested`.
pub fn parse_charge_already_active(message: &str) -> Option<ChargeAlreadyActive> {
    if vehicle_reason_is(message, "is_charging")
        || message.to_ascii_lowercase().contains("already charging")
    {
        Some(ChargeAlreadyActive::Charging)
    } else if vehicle_reason_is(message, "requested") {
        Some(ChargeAlreadyActive::Requested)
    } else {
        None
    }
}

/// Match a short vehicle `result_reason` whether alone or embedded in our error wrappers.
fn vehicle_reason_is(message: &str, reason: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    let reason = reason.to_ascii_lowercase();
    lower == reason
        || lower.ends_with(&format!(": {reason}"))
        || lower.ends_with(&format!("reason: {reason}"))
        || lower.contains(&format!("could not execute command: {reason}"))
}

/// Temporary limit used to clear Tesla's "Complete" plug-session state.
/// Nudge +1, or -1 when already at the vehicle's maximum limit.
pub fn nudge_charge_limit_percent(percent: u8, max: u8) -> u8 {
    if percent >= max {
        percent.saturating_sub(1)
    } else {
        percent + 1
    }
}

/// Fleet `window_control` command: vent (crack open) or close all windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    Vent,
    Close,
}

impl WindowAction {
    pub fn command_name(self) -> &'static str {
        "window_control"
    }

    pub fn command_body_value(self) -> &'static str {
        match self {
            Self::Vent => "vent",
            Self::Close => "close",
        }
    }

    /// After a successful action, whether any window should be treated as open.
    pub fn windows_open(self) -> bool {
        matches!(self, Self::Vent)
    }

    /// If windows are open, close them; otherwise vent.
    pub fn from_windows_open(windows_open: Option<bool>) -> Self {
        if windows_open == Some(true) {
            Self::Close
        } else {
            Self::Vent
        }
    }
}

/// Fleet `set_sentry_mode` command: enable or disable Sentry Mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentryAction {
    Enable,
    Disable,
}

impl SentryAction {
    pub fn command_name(self) -> &'static str {
        "set_sentry_mode"
    }

    pub fn sentry_on(self) -> bool {
        matches!(self, Self::Enable)
    }

    /// If Sentry Mode is on, disable it; otherwise enable.
    pub fn from_sentry_on(sentry_on: Option<bool>) -> Self {
        if sentry_on == Some(true) {
            Self::Disable
        } else {
            Self::Enable
        }
    }
}

/// A seat with a heater, as the Fleet API and the car name them (left is the driver's side
/// in left-hand-drive cars).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seat {
    FrontLeft,
    FrontRight,
    RearLeft,
    RearCenter,
    RearRight,
}

impl Seat {
    pub const ALL: [Seat; 5] = [
        Seat::FrontLeft,
        Seat::FrontRight,
        Seat::RearLeft,
        Seat::RearCenter,
        Seat::RearRight,
    ];

    /// `seat_position` in the body of `remote_seat_heater_request`.
    pub fn api_index(self) -> u8 {
        match self {
            Self::FrontLeft => 0,
            Self::FrontRight => 1,
            Self::RearLeft => 2,
            Self::RearCenter => 4,
            Self::RearRight => 5,
        }
    }

    /// Name on the command line.
    pub fn slug(self) -> &'static str {
        match self {
            Self::FrontLeft => "front-left",
            Self::FrontRight => "front-right",
            Self::RearLeft => "rear-left",
            Self::RearCenter => "rear-center",
            Self::RearRight => "rear-right",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FrontLeft => "Front left seat",
            Self::FrontRight => "Front right seat",
            Self::RearLeft => "Rear left seat",
            Self::RearCenter => "Rear center seat",
            Self::RearRight => "Rear right seat",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "driver" => Some(Self::FrontLeft),
            "passenger" => Some(Self::FrontRight),
            other => Self::ALL.into_iter().find(|seat| seat.slug() == other),
        }
    }
}

/// Highest seat heater level; 0 is off.
pub const MAX_SEAT_HEAT_LEVEL: u8 = 3;

/// What `set_climate_keeper_mode` keeps the climate doing after everyone leaves the car.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClimateKeeperMode {
    Off,
    Keep,
    Dog,
    Camp,
}

impl ClimateKeeperMode {
    pub const ALL: [ClimateKeeperMode; 4] = [Self::Off, Self::Keep, Self::Dog, Self::Camp];

    /// `climate_keeper_mode` in the command body, and the value in the protocol enum.
    pub fn api_value(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Keep => 1,
            Self::Dog => 2,
            Self::Camp => 3,
        }
    }

    /// As `climate_state.climate_keeper_mode` reports it, and as the command line takes it.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Keep => "keep",
            Self::Dog => "dog",
            Self::Camp => "camp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Keep => "keep",
            Self::Dog => "dog mode",
            Self::Camp => "camp mode",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        let slug = slug.to_ascii_lowercase();
        Self::ALL.into_iter().find(|mode| mode.slug() == slug)
    }
}

/// Cabin overheat protection setting (`set_cabin_overheat_protection`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverheatProtection {
    Off,
    On,
    /// Fan without air conditioning. Not every car supports it.
    FanOnly,
}

impl OverheatProtection {
    pub const ALL: [OverheatProtection; 3] = [Self::Off, Self::On, Self::FanOnly];

    pub fn on(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn fan_only(self) -> bool {
        matches!(self, Self::FanOnly)
    }

    /// As `climate_state.cabin_overheat_protection` reports it.
    pub fn api_name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::On => "On",
            Self::FanOnly => "FanOnly",
        }
    }

    /// Name on the command line.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::FanOnly => "fan",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::FanOnly => "fan only",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.slug() == slug)
    }

    pub fn from_api_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.api_name().eq_ignore_ascii_case(name))
    }
}

/// A climate comfort command: everything beyond climate on/off and the target temperature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComfortAction {
    /// `level` is 0 (off) to [`MAX_SEAT_HEAT_LEVEL`].
    SeatHeat { seat: Seat, level: u8 },
    SteeringWheelHeat(bool),
    /// Max defrost: full heat on the windscreen and windows.
    MaxDefrost(bool),
    Keeper(ClimateKeeperMode),
    OverheatProtection(OverheatProtection),
}

impl ComfortAction {
    pub fn command_name(self) -> &'static str {
        match self {
            Self::SeatHeat { .. } => "remote_seat_heater_request",
            Self::SteeringWheelHeat(_) => "remote_steering_wheel_heater_request",
            Self::MaxDefrost(_) => "set_preconditioning_max",
            Self::Keeper(_) => "set_climate_keeper_mode",
            Self::OverheatProtection(_) => "set_cabin_overheat_protection",
        }
    }

    /// Body of the Fleet API (or proxy) request.
    pub fn command_body(self) -> serde_json::Value {
        match self {
            Self::SeatHeat { seat, level } => {
                serde_json::json!({ "seat_position": seat.api_index(), "level": level })
            }
            Self::SteeringWheelHeat(on) => serde_json::json!({ "on": on }),
            Self::MaxDefrost(on) => serde_json::json!({ "on": on, "manual_override": false }),
            Self::Keeper(mode) => {
                serde_json::json!({ "climate_keeper_mode": mode.api_value(), "manual_override": false })
            }
            Self::OverheatProtection(mode) => {
                serde_json::json!({ "on": mode.on(), "fan_only": mode.fan_only() })
            }
        }
    }

    /// Status line while the command runs.
    pub fn pending_message(self) -> String {
        match self {
            Self::SeatHeat { seat, level: 0 } => format!("Turning {} heat off...", seat.label().to_lowercase()),
            Self::SeatHeat { seat, level } => {
                format!("Setting {} heat to {level}...", seat.label().to_lowercase())
            }
            Self::SteeringWheelHeat(true) => "Turning steering wheel heat on...".into(),
            Self::SteeringWheelHeat(false) => "Turning steering wheel heat off...".into(),
            Self::MaxDefrost(true) => "Turning max defrost on...".into(),
            Self::MaxDefrost(false) => "Turning max defrost off...".into(),
            Self::Keeper(mode) => format!("Setting climate keeper to {}...", mode.label()),
            Self::OverheatProtection(mode) => {
                format!("Setting cabin overheat protection to {}...", mode.label())
            }
        }
    }

    /// Status line once the car has accepted the command.
    pub fn success_message(self) -> String {
        match self {
            Self::SeatHeat { seat, level: 0 } => format!("{} heat off", seat.label()),
            Self::SeatHeat { seat, level } => format!("{} heat set to {level}", seat.label()),
            Self::SteeringWheelHeat(true) => "Steering wheel heat on".into(),
            Self::SteeringWheelHeat(false) => "Steering wheel heat off".into(),
            Self::MaxDefrost(true) => "Max defrost on".into(),
            Self::MaxDefrost(false) => "Max defrost off".into(),
            Self::Keeper(mode) => format!("Climate keeper set to {}", mode.label()),
            Self::OverheatProtection(mode) => {
                format!("Cabin overheat protection set to {}", mode.label())
            }
        }
    }
}

/// Fleet `charge_port_door_open` / `charge_port_door_close` commands.
///
/// With a cable plugged in, opening the port unlocks the connector instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargePortAction {
    Open,
    Close,
}

impl ChargePortAction {
    pub fn command_name(self) -> &'static str {
        match self {
            Self::Open => "charge_port_door_open",
            Self::Close => "charge_port_door_close",
        }
    }

    pub fn port_open(self) -> bool {
        matches!(self, Self::Open)
    }

    /// If the port is open, close it; otherwise open.
    pub fn from_port_open(port_open: Option<bool>) -> Self {
        if port_open == Some(true) {
            Self::Close
        } else {
            Self::Open
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_actively_charging, is_already_set_reason, is_charge_complete_state,
        is_charge_session_complete_reason, nudge_charge_limit_percent, parse_charge_already_active,
        ChargeAction, ChargeAlreadyActive, ClimateAction, LockAction, SentryAction, WindowAction,
    };

    #[test]
    fn comfort_actions_build_the_bodies_the_fleet_api_expects() {
        use super::{ClimateKeeperMode, ComfortAction, OverheatProtection, Seat};
        use serde_json::json;

        let rear_right = ComfortAction::SeatHeat { seat: Seat::RearRight, level: 2 };
        assert_eq!(rear_right.command_name(), "remote_seat_heater_request");
        assert_eq!(rear_right.command_body(), json!({ "seat_position": 5, "level": 2 }));
        assert_eq!(
            ComfortAction::Keeper(ClimateKeeperMode::Dog).command_body(),
            json!({ "climate_keeper_mode": 2, "manual_override": false })
        );
        assert_eq!(
            ComfortAction::OverheatProtection(OverheatProtection::FanOnly).command_body(),
            json!({ "on": true, "fan_only": true })
        );
        assert_eq!(
            ComfortAction::OverheatProtection(OverheatProtection::Off).command_body(),
            json!({ "on": false, "fan_only": false })
        );
    }

    #[test]
    fn seats_and_modes_parse_from_their_command_line_names() {
        use super::{ClimateKeeperMode, OverheatProtection, Seat};

        assert_eq!(Seat::from_slug("driver"), Some(Seat::FrontLeft));
        assert_eq!(Seat::from_slug("rear-center"), Some(Seat::RearCenter));
        assert_eq!(Seat::from_slug("trunk"), None);
        assert_eq!(ClimateKeeperMode::from_slug("Dog"), Some(ClimateKeeperMode::Dog));
        assert_eq!(OverheatProtection::from_slug("fan"), Some(OverheatProtection::FanOnly));
        assert_eq!(
            OverheatProtection::from_api_name("FanOnly"),
            Some(OverheatProtection::FanOnly)
        );
    }

    #[test]
    fn from_port_open_closes_only_a_known_open_port() {
        use super::ChargePortAction;
        assert_eq!(ChargePortAction::from_port_open(Some(true)), ChargePortAction::Close);
        assert_eq!(ChargePortAction::from_port_open(Some(false)), ChargePortAction::Open);
        assert_eq!(ChargePortAction::from_port_open(None), ChargePortAction::Open);
    }

    #[test]
    fn from_sentry_on_enables_when_off_or_unknown() {
        assert_eq!(SentryAction::from_sentry_on(Some(false)), SentryAction::Enable);
        assert_eq!(SentryAction::from_sentry_on(None), SentryAction::Enable);
    }

    #[test]
    fn from_sentry_on_disables_when_on() {
        assert_eq!(SentryAction::from_sentry_on(Some(true)), SentryAction::Disable);
    }

    #[test]
    fn from_locked_locks_when_unlocked_or_unknown() {
        assert_eq!(LockAction::from_locked(Some(false)), LockAction::Lock);
        assert_eq!(LockAction::from_locked(None), LockAction::Lock);
    }

    #[test]
    fn from_locked_unlocks_when_locked() {
        assert_eq!(LockAction::from_locked(Some(true)), LockAction::Unlock);
    }

    #[test]
    fn from_climate_on_starts_when_off_or_unknown() {
        assert_eq!(ClimateAction::from_climate_on(Some(false)), ClimateAction::Start);
        assert_eq!(ClimateAction::from_climate_on(None), ClimateAction::Start);
    }

    #[test]
    fn from_climate_on_stops_when_on() {
        assert_eq!(ClimateAction::from_climate_on(Some(true)), ClimateAction::Stop);
    }

    #[test]
    fn from_windows_open_vents_when_closed_or_unknown() {
        assert_eq!(WindowAction::from_windows_open(Some(false)), WindowAction::Vent);
        assert_eq!(WindowAction::from_windows_open(None), WindowAction::Vent);
    }

    #[test]
    fn from_windows_open_closes_when_open() {
        assert_eq!(WindowAction::from_windows_open(Some(true)), WindowAction::Close);
    }

    #[test]
    fn charge_toggle_stops_when_charging() {
        assert!(is_actively_charging(Some("Charging")));
        assert_eq!(
            ChargeAction::from_charging_state(Some("Charging")),
            ChargeAction::Stop
        );
    }

    #[test]
    fn charge_toggle_starts_when_idle() {
        assert!(!is_actively_charging(Some("Complete")));
        assert_eq!(
            ChargeAction::from_charging_state(Some("Stopped")),
            ChargeAction::Start
        );
        assert_eq!(ChargeAction::from_charging_state(None), ChargeAction::Start);
    }

    #[test]
    fn detects_charge_session_complete_reason() {
        assert!(is_charge_session_complete_reason("complete"));
        assert!(is_charge_session_complete_reason(
            "car could not execute command: complete"
        ));
        assert!(is_charge_session_complete_reason(
            "API error: car could not execute command: complete"
        ));
        assert!(!is_charge_session_complete_reason("hvac rejected"));
        assert!(!is_charge_session_complete_reason("incomplete data"));
    }

    #[test]
    fn nudge_charge_limit_plus_one_except_at_100() {
        assert_eq!(nudge_charge_limit_percent(80, 100), 81);
        assert_eq!(nudge_charge_limit_percent(99, 100), 100);
        assert_eq!(nudge_charge_limit_percent(100, 100), 99);
        assert_eq!(nudge_charge_limit_percent(90, 90), 89);
    }

    #[test]
    fn detects_already_set_reason() {
        assert!(is_already_set_reason("already_set"));
        assert!(is_already_set_reason(
            "API error: car could not execute command: already_set"
        ));
        assert!(!is_already_set_reason("complete"));
    }

    #[test]
    fn detects_complete_charging_state() {
        assert!(is_charge_complete_state(Some("Complete")));
        assert!(is_charge_complete_state(Some("complete")));
        assert!(!is_charge_complete_state(Some("Stopped")));
        assert!(!is_charge_complete_state(None));
    }

    #[test]
    fn detects_already_charging_reason() {
        assert_eq!(
            parse_charge_already_active("is_charging"),
            Some(ChargeAlreadyActive::Charging)
        );
        assert_eq!(
            parse_charge_already_active("car could not execute command: is_charging"),
            Some(ChargeAlreadyActive::Charging)
        );
        assert_eq!(
            parse_charge_already_active("requested"),
            Some(ChargeAlreadyActive::Requested)
        );
        assert_eq!(
            parse_charge_already_active("API error: car could not execute command: requested"),
            Some(ChargeAlreadyActive::Requested)
        );
        assert_eq!(parse_charge_already_active("complete"), None);
        assert_eq!(parse_charge_already_active("not_charging"), None);
        assert_eq!(parse_charge_already_active("not_requested"), None);
    }
}