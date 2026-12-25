mod charge_limit;
mod charging_amps;
mod client;
mod commands;
mod debug_curl;
mod details;
mod service;
mod temperature;
mod vehicles;

pub use charge_limit::{
    clamp_charge_limit, parse_charge_limit, resolve_charge_limit_bounds, ChargeLimitBounds,
    CHARGE_LIMIT_STEP, MAX_CHARGE_LIMIT_PERCENT, MIN_CHARGE_LIMIT_PERCENT,
};
pub use charging_amps::{
    clamp_charging_amps, parse_charging_amps, resolve_charging_amps_bounds, ChargingAmpsBounds,
    CHARGING_AMPS_STEP, DEFAULT_MAX_CHARGING_AMPS, HIGHEST_CHARGING_AMPS, MIN_CHARGING_AMPS,
};
pub use client::{needs_partner_registration, FleetClient};
pub use commands::{
    charge_session_complete_message, is_actively_charging, is_already_set_reason,
    is_charge_complete_state, is_charge_session_complete_reason, nudge_charge_limit_percent,
    parse_charge_already_active, ChargeAction, ChargeAlreadyActive, ChargePortAction,
    ClimateAction, ClimateKeeperMode, ComfortAction, LockAction, OverheatProtection, Seat,
    SentryAction, WindowAction, MAX_SEAT_HEAT_LEVEL,
};
pub use details::VehicleDetails;
pub use temperature::{
    celsius_to_display, celsius_to_setting_display, clamp_setting_display, display_to_celsius,
    format_temp, parse_display_temperature, resolve_celsius_bounds, round_celsius_for_api,
    temp_adjust_step,
    validate_celsius, CelsiusBounds, MAX_TEMP_CELSIUS, MIN_TEMP_CELSIUS,
};
pub use service::{
    ChargeCommandReport, ChargeCommandResult, ChargeResumeTiming, FleetApi, VehicleRefreshResult,
};
pub use vehicles::Vehicle;