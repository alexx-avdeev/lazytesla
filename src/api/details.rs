use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::commands::{ClimateKeeperMode, ComfortAction, OverheatProtection, Seat};
use crate::api::temperature;
use crate::api::vehicles::Vehicle;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VehicleDetails {
    pub vin: String,
    pub display_name: String,
    pub state: String,
    pub in_service: bool,
    pub battery_level: Option<u8>,
    pub charging_state: Option<String>,
    pub battery_range: Option<f64>,
    /// Range added per hour while charging (miles/hour from Fleet API).
    #[serde(default)]
    pub charge_rate: Option<f64>,
    pub charge_limit_soc: Option<u8>,
    #[serde(default)]
    pub charge_limit_soc_min: Option<u8>,
    #[serde(default)]
    pub charge_limit_soc_max: Option<u8>,
    /// Charging current the car is set to draw, in amps.
    #[serde(default)]
    pub charging_amps: Option<u8>,
    /// Most the car can ask for on the current connection, in amps.
    #[serde(default)]
    pub charging_amps_max: Option<u8>,
    /// Current actually flowing, in amps.
    #[serde(default)]
    pub charger_actual_current: Option<i32>,
    #[serde(default)]
    pub charger_voltage: Option<i32>,
    /// Charger power in kW.
    #[serde(default)]
    pub charger_power: Option<f64>,
    #[serde(default)]
    pub minutes_to_full_charge: Option<i32>,
    #[serde(default)]
    pub charge_port_door_open: Option<bool>,
    pub locked: Option<bool>,
    /// Front driver window state from vehicle_data (0 = closed, >0 = open).
    #[serde(default)]
    pub fd_window: Option<u8>,
    #[serde(default)]
    pub fp_window: Option<u8>,
    #[serde(default)]
    pub rd_window: Option<u8>,
    #[serde(default)]
    pub rp_window: Option<u8>,
    /// Whether Sentry Mode is on. `None` if unknown or unsupported.
    #[serde(default)]
    pub sentry_mode: Option<bool>,
    pub odometer: Option<f64>,
    pub car_version: Option<String>,
    /// Whether someone is in the car. `None` if the car did not report it.
    #[serde(default)]
    pub user_present: Option<bool>,
    /// Doors and trunks: `true` when open. `None` if the car did not report it.
    #[serde(default)]
    pub driver_front_door_open: Option<bool>,
    #[serde(default)]
    pub driver_rear_door_open: Option<bool>,
    #[serde(default)]
    pub passenger_front_door_open: Option<bool>,
    #[serde(default)]
    pub passenger_rear_door_open: Option<bool>,
    #[serde(default)]
    pub frunk_open: Option<bool>,
    #[serde(default)]
    pub trunk_open: Option<bool>,
    /// Tire pressures in bar, whatever unit the car displays.
    #[serde(default)]
    pub tire_pressure_fl: Option<f64>,
    #[serde(default)]
    pub tire_pressure_fr: Option<f64>,
    #[serde(default)]
    pub tire_pressure_rl: Option<f64>,
    #[serde(default)]
    pub tire_pressure_rr: Option<f64>,
    /// True when the car flags any tire as low.
    #[serde(default)]
    pub tire_pressure_warning: Option<bool>,
    /// Unit the car displays pressures in: `Psi` or `Bar`.
    #[serde(default)]
    pub tire_pressure_units: Option<String>,
    /// `available`, `scheduled`, `downloading`, `downloading_wifi_wait`, `installing`,
    /// or empty when no update is waiting. `None` if unknown.
    #[serde(default)]
    pub software_update_status: Option<String>,
    /// Version of the waiting update.
    #[serde(default)]
    pub software_update_version: Option<String>,
    #[serde(default)]
    pub software_update_download_percent: Option<u8>,
    #[serde(default)]
    pub software_update_install_percent: Option<u8>,
    pub inside_temp: Option<f64>,
    pub outside_temp: Option<f64>,
    pub climate_on: Option<bool>,
    pub driver_temp_setting: Option<f64>,
    pub passenger_temp_setting: Option<f64>,
    pub min_avail_temp_celsius: Option<f64>,
    pub max_avail_temp_celsius: Option<f64>,
    pub temperature_units: Option<String>,
    /// Seat heater levels, 0 (off) to 3. `None` for a seat the car did not report.
    #[serde(default)]
    pub seat_heater_left: Option<u8>,
    #[serde(default)]
    pub seat_heater_right: Option<u8>,
    #[serde(default)]
    pub seat_heater_rear_left: Option<u8>,
    #[serde(default)]
    pub seat_heater_rear_center: Option<u8>,
    #[serde(default)]
    pub seat_heater_rear_right: Option<u8>,
    #[serde(default)]
    pub steering_wheel_heater: Option<bool>,
    /// 0 off, 1 normal, 2 max defrost.
    #[serde(default)]
    pub defrost_mode: Option<u8>,
    /// `off`, `keep`, `dog` or `camp`.
    #[serde(default)]
    pub climate_keeper_mode: Option<String>,
    /// `Off`, `On` or `FanOnly`.
    #[serde(default)]
    pub cabin_overheat_protection: Option<String>,
    #[serde(default)]
    pub supports_fan_only_cabin_overheat_protection: Option<bool>,
    /// True when this came from Tesla's cache (`vehicle_data_cached`) rather than from the
    /// car itself. `fetched_at` is then when the car last reported, not when we asked.
    #[serde(default)]
    pub cached: bool,
    pub fetched_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct VehicleDataResponse {
    pub response: VehicleDataRaw,
}

#[derive(Debug, Deserialize)]
pub struct VehicleDataRaw {
    /// Missing from `vehicle_data_cached`, which returns only the state blocks.
    #[serde(default)]
    pub vin: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub in_service: bool,
    #[serde(default)]
    pub charge_state: Option<ChargeStateRaw>,
    #[serde(default)]
    pub vehicle_state: Option<VehicleStateRaw>,
    #[serde(default)]
    pub climate_state: Option<ClimateStateRaw>,
    #[serde(default)]
    pub gui_settings: Option<GuiSettingsRaw>,
}

#[derive(Debug, Deserialize)]
pub struct ChargeStateRaw {
    /// When the car reported this block, in milliseconds since the epoch.
    #[serde(default)]
    pub timestamp: Option<i64>,
    #[serde(default)]
    pub battery_level: Option<u8>,
    #[serde(default)]
    pub charging_state: Option<String>,
    #[serde(default)]
    pub battery_range: Option<f64>,
    /// Miles of range added per hour (Fleet `charge_state.charge_rate`).
    #[serde(default)]
    pub charge_rate: Option<f64>,
    #[serde(default)]
    pub charge_limit_soc: Option<u8>,
    #[serde(default)]
    pub charge_limit_soc_min: Option<u8>,
    #[serde(default)]
    pub charge_limit_soc_max: Option<u8>,
    /// Amps the car is set to draw. Older firmware reports only `charge_amps`.
    #[serde(default)]
    pub charge_current_request: Option<i32>,
    #[serde(default)]
    pub charge_amps: Option<i32>,
    #[serde(default)]
    pub charge_current_request_max: Option<i32>,
    #[serde(default)]
    pub charger_actual_current: Option<i32>,
    #[serde(default)]
    pub charger_voltage: Option<i32>,
    /// kW.
    #[serde(default)]
    pub charger_power: Option<f64>,
    #[serde(default)]
    pub minutes_to_full_charge: Option<i32>,
    #[serde(default)]
    pub charge_port_door_open: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct VehicleStateRaw {
    #[serde(default)]
    pub vehicle_name: Option<String>,
    #[serde(default)]
    pub locked: Option<bool>,
    #[serde(default)]
    pub odometer: Option<f64>,
    #[serde(default)]
    pub car_version: Option<String>,
    /// Window position: 0 closed, non-zero open/vented (Fleet vehicle_data).
    #[serde(default)]
    pub fd_window: Option<u8>,
    #[serde(default)]
    pub fp_window: Option<u8>,
    #[serde(default)]
    pub rd_window: Option<u8>,
    #[serde(default)]
    pub rp_window: Option<u8>,
    #[serde(default)]
    pub sentry_mode: Option<bool>,
    #[serde(default)]
    pub is_user_present: Option<bool>,
    /// Doors and trunks: 0 closed, non-zero open. `df`/`dr` are the driver side front and
    /// rear, `pf`/`pr` the passenger side, `ft` the frunk and `rt` the trunk.
    #[serde(default)]
    pub df: Option<i64>,
    #[serde(default)]
    pub dr: Option<i64>,
    #[serde(default)]
    pub pf: Option<i64>,
    #[serde(default)]
    pub pr: Option<i64>,
    #[serde(default)]
    pub ft: Option<i64>,
    #[serde(default)]
    pub rt: Option<i64>,
    /// Bar.
    #[serde(default)]
    pub tpms_pressure_fl: Option<f64>,
    #[serde(default)]
    pub tpms_pressure_fr: Option<f64>,
    #[serde(default)]
    pub tpms_pressure_rl: Option<f64>,
    #[serde(default)]
    pub tpms_pressure_rr: Option<f64>,
    #[serde(default)]
    pub tpms_soft_warning_fl: Option<bool>,
    #[serde(default)]
    pub tpms_soft_warning_fr: Option<bool>,
    #[serde(default)]
    pub tpms_soft_warning_rl: Option<bool>,
    #[serde(default)]
    pub tpms_soft_warning_rr: Option<bool>,
    #[serde(default)]
    pub tpms_hard_warning_fl: Option<bool>,
    #[serde(default)]
    pub tpms_hard_warning_fr: Option<bool>,
    #[serde(default)]
    pub tpms_hard_warning_rl: Option<bool>,
    #[serde(default)]
    pub tpms_hard_warning_rr: Option<bool>,
    #[serde(default)]
    pub software_update: Option<SoftwareUpdateRaw>,
}

#[derive(Debug, Deserialize)]
pub struct SoftwareUpdateRaw {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub download_perc: Option<i64>,
    #[serde(default)]
    pub install_perc: Option<i64>,
}

impl VehicleStateRaw {
    /// Whether any tire has a pressure warning. `None` if the car reported no flags.
    fn tire_pressure_warning(&self) -> Option<bool> {
        let flags = [
            self.tpms_soft_warning_fl,
            self.tpms_soft_warning_fr,
            self.tpms_soft_warning_rl,
            self.tpms_soft_warning_rr,
            self.tpms_hard_warning_fl,
            self.tpms_hard_warning_fr,
            self.tpms_hard_warning_rl,
            self.tpms_hard_warning_rr,
        ];
        if flags.iter().all(Option::is_none) {
            return None;
        }
        Some(flags.contains(&Some(true)))
    }
}

#[derive(Debug, Deserialize)]
pub struct ClimateStateRaw {
    #[serde(default)]
    pub inside_temp: Option<f64>,
    #[serde(default)]
    pub outside_temp: Option<f64>,
    #[serde(default)]
    pub is_climate_on: Option<bool>,
    #[serde(default)]
    pub driver_temp_setting: Option<f64>,
    #[serde(default)]
    pub passenger_temp_setting: Option<f64>,
    #[serde(default)]
    pub min_avail_temp: Option<f64>,
    #[serde(default)]
    pub max_avail_temp: Option<f64>,
    #[serde(default)]
    pub seat_heater_left: Option<i32>,
    #[serde(default)]
    pub seat_heater_right: Option<i32>,
    #[serde(default)]
    pub seat_heater_rear_left: Option<i32>,
    #[serde(default)]
    pub seat_heater_rear_center: Option<i32>,
    #[serde(default)]
    pub seat_heater_rear_right: Option<i32>,
    #[serde(default)]
    pub steering_wheel_heater: Option<bool>,
    #[serde(default)]
    pub defrost_mode: Option<i32>,
    #[serde(default)]
    pub climate_keeper_mode: Option<String>,
    #[serde(default)]
    pub cabin_overheat_protection: Option<String>,
    #[serde(default)]
    pub supports_fan_only_cabin_overheat_protection: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct GuiSettingsRaw {
    #[serde(default)]
    pub gui_temperature_units: Option<String>,
    #[serde(default)]
    pub gui_tirepressure_units: Option<String>,
}

impl VehicleDetails {
    pub fn from_raw(raw: VehicleDataRaw) -> Self {
        let display_name = resolve_display_name(&raw);

        Self {
            vin: raw.vin,
            display_name,
            state: raw.state,
            in_service: raw.in_service,
            battery_level: raw.charge_state.as_ref().and_then(|c| c.battery_level),
            charging_state: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charging_state.clone()),
            battery_range: raw.charge_state.as_ref().and_then(|c| c.battery_range),
            charge_rate: raw.charge_state.as_ref().and_then(|c| c.charge_rate),
            charge_limit_soc: raw.charge_state.as_ref().and_then(|c| c.charge_limit_soc),
            charge_limit_soc_min: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charge_limit_soc_min),
            charge_limit_soc_max: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charge_limit_soc_max),
            charging_amps: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charge_current_request.or(c.charge_amps))
                .and_then(|amps| u8::try_from(amps).ok()),
            charging_amps_max: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charge_current_request_max)
                .and_then(|amps| u8::try_from(amps).ok()),
            charger_actual_current: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charger_actual_current),
            charger_voltage: raw.charge_state.as_ref().and_then(|c| c.charger_voltage),
            charger_power: raw.charge_state.as_ref().and_then(|c| c.charger_power),
            minutes_to_full_charge: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.minutes_to_full_charge),
            charge_port_door_open: raw
                .charge_state
                .as_ref()
                .and_then(|c| c.charge_port_door_open),
            locked: raw.vehicle_state.as_ref().and_then(|v| v.locked),
            fd_window: raw.vehicle_state.as_ref().and_then(|v| v.fd_window),
            fp_window: raw.vehicle_state.as_ref().and_then(|v| v.fp_window),
            rd_window: raw.vehicle_state.as_ref().and_then(|v| v.rd_window),
            rp_window: raw.vehicle_state.as_ref().and_then(|v| v.rp_window),
            sentry_mode: raw.vehicle_state.as_ref().and_then(|v| v.sentry_mode),
            odometer: raw.vehicle_state.as_ref().and_then(|v| v.odometer),
            car_version: raw
                .vehicle_state
                .as_ref()
                .and_then(|v| v.car_version.clone()),
            user_present: raw.vehicle_state.as_ref().and_then(|v| v.is_user_present),
            driver_front_door_open: closure_open(&raw.vehicle_state, |v| v.df),
            driver_rear_door_open: closure_open(&raw.vehicle_state, |v| v.dr),
            passenger_front_door_open: closure_open(&raw.vehicle_state, |v| v.pf),
            passenger_rear_door_open: closure_open(&raw.vehicle_state, |v| v.pr),
            frunk_open: closure_open(&raw.vehicle_state, |v| v.ft),
            trunk_open: closure_open(&raw.vehicle_state, |v| v.rt),
            tire_pressure_fl: raw.vehicle_state.as_ref().and_then(|v| v.tpms_pressure_fl),
            tire_pressure_fr: raw.vehicle_state.as_ref().and_then(|v| v.tpms_pressure_fr),
            tire_pressure_rl: raw.vehicle_state.as_ref().and_then(|v| v.tpms_pressure_rl),
            tire_pressure_rr: raw.vehicle_state.as_ref().and_then(|v| v.tpms_pressure_rr),
            tire_pressure_warning: raw
                .vehicle_state
                .as_ref()
                .and_then(|v| v.tire_pressure_warning()),
            tire_pressure_units: raw
                .gui_settings
                .as_ref()
                .and_then(|g| g.gui_tirepressure_units.clone()),
            software_update_status: software_update(&raw.vehicle_state)
                .and_then(|update| update.status.as_deref())
                .map(|status| status.trim().to_string()),
            software_update_version: software_update(&raw.vehicle_state)
                .and_then(|update| update.version.as_deref())
                .map(str::trim)
                .filter(|version| !version.is_empty())
                .map(str::to_string),
            software_update_download_percent: software_update(&raw.vehicle_state)
                .and_then(|update| update.download_perc)
                .and_then(|percent| u8::try_from(percent).ok()),
            software_update_install_percent: software_update(&raw.vehicle_state)
                .and_then(|update| update.install_perc)
                .and_then(|percent| u8::try_from(percent).ok()),
            inside_temp: convert_temp_for_display(
                raw.climate_state.as_ref().and_then(|c| c.inside_temp),
                raw.gui_settings
                    .as_ref()
                    .and_then(|g| g.gui_temperature_units.as_deref()),
            ),
            outside_temp: convert_temp_for_display(
                raw.climate_state.as_ref().and_then(|c| c.outside_temp),
                raw.gui_settings
                    .as_ref()
                    .and_then(|g| g.gui_temperature_units.as_deref()),
            ),
            climate_on: raw.climate_state.as_ref().and_then(|c| c.is_climate_on),
            driver_temp_setting: convert_temp_for_setting(
                raw.climate_state
                    .as_ref()
                    .and_then(|c| c.driver_temp_setting),
                raw.gui_settings
                    .as_ref()
                    .and_then(|g| g.gui_temperature_units.as_deref()),
            ),
            passenger_temp_setting: convert_temp_for_setting(
                raw.climate_state
                    .as_ref()
                    .and_then(|c| c.passenger_temp_setting),
                raw.gui_settings
                    .as_ref()
                    .and_then(|g| g.gui_temperature_units.as_deref()),
            ),
            min_avail_temp_celsius: raw.climate_state.as_ref().and_then(|c| c.min_avail_temp),
            max_avail_temp_celsius: raw.climate_state.as_ref().and_then(|c| c.max_avail_temp),
            temperature_units: raw
                .gui_settings
                .as_ref()
                .and_then(|g| g.gui_temperature_units.clone()),
            seat_heater_left: climate_level(&raw.climate_state, |c| c.seat_heater_left),
            seat_heater_right: climate_level(&raw.climate_state, |c| c.seat_heater_right),
            seat_heater_rear_left: climate_level(&raw.climate_state, |c| c.seat_heater_rear_left),
            seat_heater_rear_center: climate_level(&raw.climate_state, |c| {
                c.seat_heater_rear_center
            }),
            seat_heater_rear_right: climate_level(&raw.climate_state, |c| c.seat_heater_rear_right),
            steering_wheel_heater: raw
                .climate_state
                .as_ref()
                .and_then(|c| c.steering_wheel_heater),
            defrost_mode: climate_level(&raw.climate_state, |c| c.defrost_mode),
            climate_keeper_mode: raw
                .climate_state
                .as_ref()
                .and_then(|c| c.climate_keeper_mode.clone()),
            cabin_overheat_protection: raw
                .climate_state
                .as_ref()
                .and_then(|c| c.cabin_overheat_protection.clone()),
            supports_fan_only_cabin_overheat_protection: raw
                .climate_state
                .as_ref()
                .and_then(|c| c.supports_fan_only_cabin_overheat_protection),
            cached: false,
            fetched_at: Utc::now(),
        }
    }

    /// Details from a `vehicle_data_cached` response: what the car last reported to Tesla.
    ///
    /// That response has no identity or connectivity fields, so those come from `vehicle`
    /// (the vehicle list). `fetched_at` is the time the car reported, so the age is honest.
    pub fn from_cached(raw: VehicleDataRaw, vehicle: &Vehicle) -> Self {
        let reported_at = raw
            .charge_state
            .as_ref()
            .and_then(|c| c.timestamp)
            .and_then(DateTime::<Utc>::from_timestamp_millis);

        let mut details = Self::from_raw(raw);
        details.vin = vehicle.vin.clone();
        details.display_name = vehicle.display_name.clone();
        details.state = vehicle.state.clone();
        details.in_service = vehicle.in_service;
        details.cached = true;
        if let Some(reported_at) = reported_at {
            details.fetched_at = reported_at;
        }
        details
    }

    /// Whether these cached details should give way to `previous`, the copy we already
    /// have. Tesla's cache can be older than our own last live read of the car.
    pub fn is_older_than(&self, previous: &Self) -> bool {
        self.cached && self.fetched_at < previous.fetched_at
    }

    /// Tesla's cache leaves out some of what a live read has (windows, odometer, the
    /// available temperature range). Keep the last known values for those.
    pub fn fill_missing_from(&mut self, previous: &Self) {
        self.fd_window = self.fd_window.or(previous.fd_window);
        self.fp_window = self.fp_window.or(previous.fp_window);
        self.rd_window = self.rd_window.or(previous.rd_window);
        self.rp_window = self.rp_window.or(previous.rp_window);
        self.odometer = self.odometer.or(previous.odometer);
        self.min_avail_temp_celsius = self
            .min_avail_temp_celsius
            .or(previous.min_avail_temp_celsius);
        self.max_avail_temp_celsius = self
            .max_avail_temp_celsius
            .or(previous.max_avail_temp_celsius);
        self.steering_wheel_heater = self
            .steering_wheel_heater
            .or(previous.steering_wheel_heater);
        self.defrost_mode = self.defrost_mode.or(previous.defrost_mode);
        self.seat_heater_left = self.seat_heater_left.or(previous.seat_heater_left);
        self.seat_heater_right = self.seat_heater_right.or(previous.seat_heater_right);
        self.seat_heater_rear_left = self
            .seat_heater_rear_left
            .or(previous.seat_heater_rear_left);
        self.seat_heater_rear_center = self
            .seat_heater_rear_center
            .or(previous.seat_heater_rear_center);
        self.seat_heater_rear_right = self
            .seat_heater_rear_right
            .or(previous.seat_heater_rear_right);
        if self.climate_keeper_mode.is_none() {
            self.climate_keeper_mode = previous.climate_keeper_mode.clone();
        }
        if self.cabin_overheat_protection.is_none() {
            self.cabin_overheat_protection = previous.cabin_overheat_protection.clone();
        }
        self.supports_fan_only_cabin_overheat_protection = self
            .supports_fan_only_cabin_overheat_protection
            .or(previous.supports_fan_only_cabin_overheat_protection);
    }

    /// Names of the doors and trunks that are open. `None` if the car reported none of them.
    pub fn open_closures(&self) -> Option<Vec<&'static str>> {
        let closures = [
            (self.driver_front_door_open, "driver door"),
            (self.passenger_front_door_open, "passenger door"),
            (self.driver_rear_door_open, "rear driver door"),
            (self.passenger_rear_door_open, "rear passenger door"),
            (self.frunk_open, "frunk"),
            (self.trunk_open, "trunk"),
        ];
        if closures.iter().all(|(open, _)| open.is_none()) {
            return None;
        }
        Some(
            closures
                .iter()
                .filter(|(open, _)| *open == Some(true))
                .map(|(_, name)| *name)
                .collect(),
        )
    }

    /// Tire pressures in bar: front left, front right, rear left, rear right.
    pub fn tire_pressures(&self) -> Option<[f64; 4]> {
        Some([
            self.tire_pressure_fl?,
            self.tire_pressure_fr?,
            self.tire_pressure_rl?,
            self.tire_pressure_rr?,
        ])
    }

    /// Whether the car displays tire pressures in bar rather than psi.
    pub fn tire_pressure_in_bar(&self) -> bool {
        self.tire_pressure_units
            .as_deref()
            .is_some_and(|units| units.eq_ignore_ascii_case("bar"))
    }

    /// Heater level of `seat`, 0 (off) to 3. `None` if the car did not report that seat.
    pub fn seat_heat(&self, seat: Seat) -> Option<u8> {
        match seat {
            Seat::FrontLeft => self.seat_heater_left,
            Seat::FrontRight => self.seat_heater_right,
            Seat::RearLeft => self.seat_heater_rear_left,
            Seat::RearCenter => self.seat_heater_rear_center,
            Seat::RearRight => self.seat_heater_rear_right,
        }
    }

    pub fn max_defrost_on(&self) -> Option<bool> {
        self.defrost_mode.map(|mode| mode >= 2)
    }

    pub fn keeper_mode(&self) -> Option<ClimateKeeperMode> {
        ClimateKeeperMode::from_slug(self.climate_keeper_mode.as_deref()?)
    }

    pub fn overheat_protection(&self) -> Option<OverheatProtection> {
        OverheatProtection::from_api_name(self.cabin_overheat_protection.as_deref()?)
    }

    /// Record what `action` set, once the car has accepted it. What follows from it (max
    /// defrost and the keeper modes also turn the climate on) is left to the next read.
    pub fn apply_comfort(&mut self, action: ComfortAction) {
        match action {
            ComfortAction::SeatHeat { seat, level } => {
                let slot = match seat {
                    Seat::FrontLeft => &mut self.seat_heater_left,
                    Seat::FrontRight => &mut self.seat_heater_right,
                    Seat::RearLeft => &mut self.seat_heater_rear_left,
                    Seat::RearCenter => &mut self.seat_heater_rear_center,
                    Seat::RearRight => &mut self.seat_heater_rear_right,
                };
                *slot = Some(level);
            }
            ComfortAction::SteeringWheelHeat(on) => self.steering_wheel_heater = Some(on),
            ComfortAction::MaxDefrost(on) => self.defrost_mode = Some(if on { 2 } else { 0 }),
            ComfortAction::Keeper(mode) => {
                self.climate_keeper_mode = Some(mode.slug().to_string());
            }
            ComfortAction::OverheatProtection(mode) => {
                self.cabin_overheat_protection = Some(mode.api_name().to_string());
            }
        }
    }

    pub fn display_temperature_unit(&self) -> &'static str {
        if temperature::uses_fahrenheit(self.temperature_units.as_deref()) {
            "F"
        } else {
            "C"
        }
    }

    pub fn target_temp_setting(&self) -> Option<f64> {
        self.driver_temp_setting.or(self.passenger_temp_setting)
    }

    pub fn temp_bounds(&self) -> temperature::CelsiusBounds {
        temperature::resolve_celsius_bounds(
            self.min_avail_temp_celsius,
            self.max_avail_temp_celsius,
        )
    }

    pub fn charge_limit_bounds(&self) -> crate::api::charge_limit::ChargeLimitBounds {
        crate::api::charge_limit::resolve_charge_limit_bounds(
            self.charge_limit_soc_min,
            self.charge_limit_soc_max,
        )
    }

    pub fn charging_amps_bounds(&self) -> crate::api::charging_amps::ChargingAmpsBounds {
        crate::api::charging_amps::resolve_charging_amps_bounds(self.charging_amps_max)
    }

    /// Whether any reported window is open. `None` if no window data is available.
    pub fn any_window_open(&self) -> Option<bool> {
        let states = [
            self.fd_window,
            self.fp_window,
            self.rd_window,
            self.rp_window,
        ];
        if states.iter().all(Option::is_none) {
            return None;
        }
        Some(states.iter().flatten().any(|&state| state > 0))
    }

    /// Human-readable window summary for the details panel.
    pub fn windows_status_label(&self) -> Option<&'static str> {
        match self.any_window_open() {
            Some(true) => Some("open"),
            Some(false) => Some("closed"),
            None => None,
        }
    }

    /// Optimistically mark all reported windows closed (0) or vented (1).
    pub fn set_windows_open_state(&mut self, open: bool) {
        let state = if open { 1 } else { 0 };
        self.fd_window = Some(state);
        self.fp_window = Some(state);
        self.rd_window = Some(state);
        self.rp_window = Some(state);
    }

    pub fn min_temp_display(&self) -> f64 {
        temperature::celsius_to_setting_display(
            self.temp_bounds().min,
            self.temperature_units.as_deref(),
        )
    }

    pub fn max_temp_display(&self) -> f64 {
        temperature::celsius_to_setting_display(
            self.temp_bounds().max,
            self.temperature_units.as_deref(),
        )
    }
}

fn resolve_display_name(raw: &VehicleDataRaw) -> String {
    raw.vehicle_state
        .as_ref()
        .and_then(|state| state.vehicle_name.as_deref())
        .filter(|name| !name.is_empty())
        .or(raw.display_name.as_deref().filter(|name| !name.is_empty()))
        .map(str::to_string)
        .unwrap_or_else(|| "Unnamed Vehicle".into())
}

/// A small non-negative number from the climate block, such as a heater level.
fn closure_open(
    state: &Option<VehicleStateRaw>,
    field: impl Fn(&VehicleStateRaw) -> Option<i64>,
) -> Option<bool> {
    state.as_ref().and_then(field).map(|value| value != 0)
}

fn software_update(state: &Option<VehicleStateRaw>) -> Option<&SoftwareUpdateRaw> {
    state.as_ref()?.software_update.as_ref()
}

fn climate_level(
    climate: &Option<ClimateStateRaw>,
    field: impl Fn(&ClimateStateRaw) -> Option<i32>,
) -> Option<u8> {
    climate
        .as_ref()
        .and_then(field)
        .and_then(|value| u8::try_from(value).ok())
}

fn convert_temp_for_display(celsius: Option<f64>, gui_units: Option<&str>) -> Option<f64> {
    celsius.map(|value| temperature::celsius_to_display(value, gui_units))
}

fn convert_temp_for_setting(celsius: Option<f64>, gui_units: Option<&str>) -> Option<f64> {
    celsius.map(|value| temperature::celsius_to_setting_display(value, gui_units))
}

#[cfg(test)]
mod tests {
    use super::{VehicleDataRaw, VehicleDetails, temperature};

    #[test]
    fn reads_and_updates_climate_comfort_state() {
        use crate::api::commands::{ClimateKeeperMode, ComfortAction, OverheatProtection, Seat};

        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "climate_state": {
                "seat_heater_left": 3, "seat_heater_right": 0, "seat_heater_rear_left": 1,
                "seat_heater_rear_right": 0, "steering_wheel_heater": true, "defrost_mode": 2,
                "climate_keeper_mode": "dog", "cabin_overheat_protection": "FanOnly",
                "supports_fan_only_cabin_overheat_protection": true
            }
        }))
        .expect("raw");
        let mut details = VehicleDetails::from_raw(raw);

        assert_eq!(details.seat_heat(Seat::FrontLeft), Some(3));
        assert_eq!(details.seat_heat(Seat::RearCenter), None);
        assert_eq!(details.steering_wheel_heater, Some(true));
        assert_eq!(details.max_defrost_on(), Some(true));
        assert_eq!(details.keeper_mode(), Some(ClimateKeeperMode::Dog));
        assert_eq!(
            details.overheat_protection(),
            Some(OverheatProtection::FanOnly)
        );

        details.apply_comfort(ComfortAction::SeatHeat {
            seat: Seat::FrontRight,
            level: 2,
        });
        details.apply_comfort(ComfortAction::MaxDefrost(false));
        details.apply_comfort(ComfortAction::Keeper(ClimateKeeperMode::Off));
        details.apply_comfort(ComfortAction::OverheatProtection(OverheatProtection::On));
        assert_eq!(details.seat_heat(Seat::FrontRight), Some(2));
        assert_eq!(details.max_defrost_on(), Some(false));
        assert_eq!(details.keeper_mode(), Some(ClimateKeeperMode::Off));
        assert_eq!(details.overheat_protection(), Some(OverheatProtection::On));
    }

    #[test]
    fn reads_charging_current_power_and_port_state() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "charge_state": {
                "charge_amps": 32,
                "charge_current_request": 32,
                "charge_current_request_max": 48,
                "charger_actual_current": 31,
                "charger_voltage": 241,
                "charger_power": 7,
                "minutes_to_full_charge": 95,
                "charge_port_door_open": true
            }
        }))
        .expect("raw");
        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.charging_amps, Some(32));
        assert_eq!(details.charging_amps_max, Some(48));
        assert_eq!(details.charger_actual_current, Some(31));
        assert_eq!(details.charger_voltage, Some(241));
        assert_eq!(details.charger_power, Some(7.0));
        assert_eq!(details.minutes_to_full_charge, Some(95));
        assert_eq!(details.charge_port_door_open, Some(true));
        assert_eq!(details.charging_amps_bounds().max, 48);
    }

    #[test]
    fn falls_back_to_charge_amps_when_the_request_field_is_missing() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "charge_state": { "charge_amps": 16 }
        }))
        .expect("raw");
        assert_eq!(VehicleDetails::from_raw(raw).charging_amps, Some(16));
    }

    #[test]
    fn keeps_celsius_when_gui_uses_c() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "climate_state": { "inside_temp": 21.0, "outside_temp": 10.0 },
            "gui_settings": { "gui_temperature_units": "C" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.inside_temp, Some(21.0));
        assert_eq!(details.outside_temp, Some(10.0));
        assert_eq!(details.display_temperature_unit(), "C");
    }

    #[test]
    fn converts_to_fahrenheit_when_gui_uses_f() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "climate_state": { "inside_temp": 22.0, "outside_temp": 0.0 },
            "gui_settings": { "gui_temperature_units": "F" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert!((details.inside_temp.unwrap() - 71.6).abs() < 0.01);
        assert!((details.outside_temp.unwrap() - 32.0).abs() < 0.01);
        assert_eq!(details.display_temperature_unit(), "F");
    }

    #[test]
    fn parses_driver_and_passenger_temp_settings() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "climate_state": {
                "driver_temp_setting": 22.0,
                "passenger_temp_setting": 23.0
            },
            "gui_settings": { "gui_temperature_units": "C" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.driver_temp_setting, Some(22.0));
        assert_eq!(details.passenger_temp_setting, Some(23.0));
        assert_eq!(details.target_temp_setting(), Some(22.0));
    }

    #[test]
    fn rounds_fahrenheit_target_settings() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "climate_state": {
                "driver_temp_setting": 22.0,
                "passenger_temp_setting": 22.0
            },
            "gui_settings": { "gui_temperature_units": "F" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.driver_temp_setting, Some(72.0));
        assert_eq!(details.passenger_temp_setting, Some(72.0));
    }

    #[test]
    fn parses_charge_rate() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "charge_state": {
                "charge_rate": 27.5,
                "charging_state": "Charging"
            }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert!((details.charge_rate.unwrap() - 27.5).abs() < f64::EPSILON);
        assert_eq!(details.charging_state.as_deref(), Some("Charging"));
    }

    #[test]
    fn parses_available_temperature_bounds() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "climate_state": {
                "min_avail_temp": 15.0,
                "max_avail_temp": 28.0
            },
            "gui_settings": { "gui_temperature_units": "F" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.min_avail_temp_celsius, Some(15.0));
        assert_eq!(details.max_avail_temp_celsius, Some(28.0));
        assert_eq!(details.min_temp_display(), 59.0);
        assert_eq!(details.max_temp_display(), 82.0);
    }

    #[test]
    fn celsius_to_fahrenheit_handles_freezing_and_boiling() {
        assert!((temperature::celsius_to_fahrenheit(0.0) - 32.0).abs() < f64::EPSILON);
        assert!((temperature::celsius_to_fahrenheit(100.0) - 212.0).abs() < f64::EPSILON);
    }

    #[test]
    fn parses_window_state_and_summarizes() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "vehicle_state": {
                "fd_window": 0,
                "fp_window": 1,
                "rd_window": 0,
                "rp_window": 0
            }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.fd_window, Some(0));
        assert_eq!(details.fp_window, Some(1));
        assert_eq!(details.any_window_open(), Some(true));
        assert_eq!(details.windows_status_label(), Some("open"));
    }

    #[test]
    fn cached_details_take_identity_from_the_vehicle_list_and_keep_the_report_time() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "charge_state": { "battery_level": 64, "timestamp": 1_797_800_000_000_i64 },
            "vehicle_state": { "locked": true, "sentry_mode": false },
            "climate_state": { "inside_temp": 20.0 },
            "gui_settings": { "gui_temperature_units": "C" }
        }))
        .unwrap();
        let vehicle = crate::api::Vehicle {
            id: "1".into(),
            vin: "5YJ3E1EA1JF000001".into(),
            display_name: "Cherry".into(),
            state: "asleep".into(),
            in_service: false,
        };

        let mut details = VehicleDetails::from_cached(raw, &vehicle);

        assert!(details.cached);
        assert_eq!(details.vin, "5YJ3E1EA1JF000001");
        assert_eq!(details.display_name, "Cherry");
        assert_eq!(details.state, "asleep");
        assert_eq!(details.battery_level, Some(64));
        assert_eq!(details.fetched_at.timestamp_millis(), 1_797_800_000_000);
        assert_eq!(details.odometer, None);

        let mut previous = details.clone();
        previous.odometer = Some(12_345.0);
        previous.fd_window = Some(1);
        previous.battery_level = Some(10);
        previous.seat_heater_left = Some(2);
        previous.climate_keeper_mode = Some("dog".into());
        previous.cabin_overheat_protection = Some("On".into());
        assert!(!details.is_older_than(&previous));
        previous.fetched_at = details.fetched_at + chrono::Duration::minutes(5);
        assert!(details.is_older_than(&previous));
        details.fill_missing_from(&previous);

        assert_eq!(details.odometer, Some(12_345.0));
        assert_eq!(details.fd_window, Some(1));
        assert_eq!(details.battery_level, Some(64));
        assert_eq!(details.seat_heater_left, Some(2));
        assert_eq!(details.climate_keeper_mode.as_deref(), Some("dog"));
        assert_eq!(details.cabin_overheat_protection.as_deref(), Some("On"));
    }

    #[test]
    fn parses_doors_tires_and_software_update() {
        let json = r#"{
            "vin": "5YJ3E1EA1JF000001",
            "state": "online",
            "vehicle_state": {
                "is_user_present": true,
                "df": 1, "dr": 0, "pf": 0, "pr": 0, "ft": 0, "rt": 1,
                "tpms_pressure_fl": 2.85, "tpms_pressure_fr": 2.875,
                "tpms_pressure_rl": 2.825, "tpms_pressure_rr": 2.875,
                "tpms_soft_warning_fl": false, "tpms_hard_warning_rr": true,
                "software_update": {
                    "status": "available", "version": "2026.44.25.15",
                    "download_perc": 100, "install_perc": 10
                }
            },
            "gui_settings": { "gui_tirepressure_units": "Psi" }
        }"#;
        let raw: VehicleDataRaw = serde_json::from_str(json).unwrap();
        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.user_present, Some(true));
        assert_eq!(details.open_closures(), Some(vec!["driver door", "trunk"]));
        assert_eq!(details.tire_pressures(), Some([2.85, 2.875, 2.825, 2.875]));
        assert_eq!(details.tire_pressure_warning, Some(true));
        assert!(!details.tire_pressure_in_bar());
        assert_eq!(details.software_update_status.as_deref(), Some("available"));
        assert_eq!(
            details.software_update_version.as_deref(),
            Some("2026.44.25.15")
        );
        assert_eq!(details.software_update_download_percent, Some(100));
    }

    #[test]
    fn no_waiting_update_has_an_empty_status_and_no_version() {
        let json = r#"{
            "vin": "5YJ3E1EA1JF000001",
            "state": "online",
            "vehicle_state": { "software_update": { "status": "", "version": " " } }
        }"#;
        let raw: VehicleDataRaw = serde_json::from_str(json).unwrap();
        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.software_update_status.as_deref(), Some(""));
        assert_eq!(details.software_update_version, None);
        assert_eq!(details.open_closures(), None);
        assert_eq!(details.tire_pressures(), None);
        assert_eq!(details.tire_pressure_warning, None);
    }

    #[test]
    fn parses_sentry_mode() {
        let json = r#"{
            "vin": "5YJ3E1EA1JF000001",
            "state": "online",
            "vehicle_state": { "sentry_mode": true }
        }"#;
        let raw: VehicleDataRaw = serde_json::from_str(json).unwrap();
        let details = VehicleDetails::from_raw(raw);
        assert_eq!(details.sentry_mode, Some(true));
    }

    #[test]
    fn windows_closed_when_all_zero() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "vehicle_state": {
                "fd_window": 0,
                "fp_window": 0,
                "rd_window": 0,
                "rp_window": 0
            }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);
        assert_eq!(details.any_window_open(), Some(false));
        assert_eq!(details.windows_status_label(), Some("closed"));
    }

    #[test]
    fn uses_vehicle_state_name_for_display_name() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "vehicle_state": { "vehicle_name": "Nikola 2.0" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.display_name, "Nikola 2.0");
    }

    #[test]
    fn falls_back_to_unnamed_vehicle_when_name_missing() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111"
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.display_name, "Unnamed Vehicle");
    }

    #[test]
    fn prefers_vehicle_state_name_over_top_level_display_name() {
        let raw: VehicleDataRaw = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111",
            "display_name": "Wrong Name",
            "vehicle_state": { "vehicle_name": "Nikola 2.0" }
        }))
        .unwrap();

        let details = VehicleDetails::from_raw(raw);

        assert_eq!(details.display_name, "Nikola 2.0");
    }
}
