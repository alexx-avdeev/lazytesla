use std::collections::HashMap;
use std::path::Path;

use std::time::Duration;

use crate::api::commands::{
    charge_session_complete_message, is_actively_charging, is_already_set_reason,
    is_charge_complete_state, is_charge_session_complete_reason, nudge_charge_limit_percent,
    parse_charge_already_active, ChargeAction, ChargeAlreadyActive, ClimateAction, LockAction,
    ChargePortAction, ComfortAction, SentryAction, WindowAction,
};
use serde_json::json;
use crate::api::details::VehicleDetails;
use crate::api::{needs_partner_registration, FleetClient, Vehicle};
use crate::auth::partner::PartnerAuth;
use crate::config::Config;
use crate::error::{AppError, Result};
use crate::vehicle_command::VehicleCommandClient;
use crate::vehicle_command::VehicleCommandError;

pub struct FleetApi {
    fleet: FleetClient,
    command: FleetClient,
    partner: PartnerAuth,
    proxy_configured: bool,
    vcp: Option<VehicleCommandClient>,
    charge_resume_timing: ChargeResumeTiming,
}

#[derive(Debug, Clone)]
pub struct VehicleRefreshResult {
    pub vehicles: Vec<Vehicle>,
    pub details: HashMap<String, VehicleDetails>,
}

impl FleetApi {
    pub fn from_config(config: &Config) -> Result<Self> {
        let vcp = if let Some(path) = &config.fleet_key_path {
            Some(
                VehicleCommandClient::new(Path::new(path), &config.audience)
                    .map_err(map_vehicle_command_error)?,
            )
        } else {
            None
        };

        Ok(Self {
            fleet: FleetClient::new(config.audience.clone()),
            command: FleetClient::for_config(config)?,
            partner: PartnerAuth::new(config.clone()),
            proxy_configured: !config.uses_native_commands()
                && config.command_proxy_url.is_some(),
            vcp,
            charge_resume_timing: ChargeResumeTiming::default(),
        })
    }

    pub fn with_clients(fleet: FleetClient, command: FleetClient, partner: PartnerAuth) -> Self {
        Self {
            fleet,
            command,
            partner,
            proxy_configured: true,
            vcp: None,
            charge_resume_timing: ChargeResumeTiming::default(),
        }
    }

    /// Override the pacing of the charge-session restart workaround (used by tests).
    pub fn with_charge_resume_timing(mut self, timing: ChargeResumeTiming) -> Self {
        self.charge_resume_timing = timing;
        self
    }

    pub async fn refresh_vehicles(
        &self,
        config: &Config,
        access_token: &str,
    ) -> Result<VehicleRefreshResult> {
        let vehicles = self.fetch_vehicles(config, access_token).await?;
        let mut details = HashMap::new();

        for vehicle in &vehicles {
            if let Some(detail) = self.fetch_details(vehicle, access_token).await {
                details.insert(vehicle.vin.clone(), detail);
            }
        }

        Ok(VehicleRefreshResult { vehicles, details })
    }

    /// Details for `vehicle` without ever waking it.
    ///
    /// A car the list reports as online is read directly. A car that is asleep or offline,
    /// or whose read fails, is answered from what it last reported to Tesla
    /// (`vehicle_data_cached`). `None` if neither has anything.
    ///
    /// Tesla's cache is only good for cars that are not online: for a car that is awake it
    /// can lag the car by hours (seen 90 minutes behind a charging car), and a live read
    /// does not refresh it.
    pub async fn fetch_details(
        &self,
        vehicle: &Vehicle,
        access_token: &str,
    ) -> Option<VehicleDetails> {
        if vehicle.state == "online"
            && let Ok(details) = self.fleet.get_vehicle_data(&vehicle.vin, access_token).await
        {
            return Some(details);
        }

        self.fleet
            .get_vehicle_data_cached(vehicle, access_token)
            .await
            .ok()
    }

    pub async fn fetch_vehicles(&self, config: &Config, access_token: &str) -> Result<Vec<Vehicle>> {
        if let Some(domain) = &config.domain {
            self.register_partner(domain).await?;
        }

        self.list_vehicles(config, access_token).await
    }

    /// List vehicles, registering the partner domain only if Tesla asks for it. Cheaper than
    /// [`Self::fetch_vehicles`] for callers that poll.
    pub async fn list_vehicles(&self, config: &Config, access_token: &str) -> Result<Vec<Vehicle>> {
        match self.fleet.list_vehicles(access_token).await {
            Ok(vehicles) => Ok(vehicles),
            Err(err) if needs_partner_registration(&err.to_string()) => {
                let Some(domain) = &config.domain else {
                    return Err(AppError::Config(config.registration_help()));
                };

                self.register_partner(domain).await?;
                self.fleet.list_vehicles(access_token).await
            }
            Err(err) => Err(err),
        }
    }

    pub async fn register_partner(&self, domain: &str) -> Result<()> {
        let partner_token = self.partner.partner_token().await?;
        self.fleet.register_partner(&partner_token, domain).await
    }

    pub async fn send_climate_command(
        &mut self,
        vin: &str,
        action: ClimateAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return match action {
                ClimateAction::Start => vcp.climate_on(vin, access_token).await,
                ClimateAction::Stop => vcp.climate_off(vin, access_token).await,
            }
            .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
            )
            .await
    }

    /// Seat and steering wheel heat, max defrost, climate keeper, cabin overheat protection.
    pub async fn send_comfort_command(
        &mut self,
        vin: &str,
        action: ComfortAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            use crate::vehicle_command::climate;
            let payload = match action {
                ComfortAction::SeatHeat { seat, level } => {
                    climate::build_seat_heater_action(seat.api_index(), level)
                }
                ComfortAction::SteeringWheelHeat(on) => {
                    climate::build_steering_wheel_heater_action(on)
                }
                ComfortAction::MaxDefrost(on) => climate::build_preconditioning_max_action(on),
                ComfortAction::Keeper(mode) => {
                    climate::build_climate_keeper_action(mode.api_value())
                }
                ComfortAction::OverheatProtection(mode) => {
                    climate::build_cabin_overheat_protection_action(mode.on(), mode.fan_only())
                }
            }
            .map_err(map_vehicle_command_error)?;
            return vcp
                .send_car_server_action(vin, access_token, payload)
                .await
                .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command_with_body(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
                action.command_body(),
            )
            .await
    }

    pub async fn send_climate_temp_command(
        &mut self,
        vin: &str,
        driver_celsius: f64,
        passenger_celsius: f64,
        access_token: &str,
    ) -> Result<()> {
        let driver = driver_celsius as f32;
        let passenger = passenger_celsius as f32;

        if let Some(vcp) = &mut self.vcp {
            return vcp
                .set_climate_temp(vin, access_token, driver, passenger)
                .await
                .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command_with_body(
                vin,
                "set_temps",
                access_token,
                self.proxy_configured,
                json!({
                    "driver_temp": driver_celsius,
                    "passenger_temp": passenger_celsius,
                }),
            )
            .await
    }

    pub async fn send_charge_limit_command(
        &mut self,
        vin: &str,
        percent: u8,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return vcp
                .set_charge_limit(vin, access_token, percent)
                .await
                .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command_with_body(
                vin,
                "set_charge_limit",
                access_token,
                self.proxy_configured,
                json!({ "percent": percent }),
            )
            .await
    }

    pub async fn send_charging_amps_command(
        &mut self,
        vin: &str,
        amps: u8,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return vcp
                .set_charging_amps(vin, access_token, amps)
                .await
                .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command_with_body(
                vin,
                "set_charging_amps",
                access_token,
                self.proxy_configured,
                json!({ "charging_amps": amps }),
            )
            .await
    }

    pub async fn send_charge_port_command(
        &mut self,
        vin: &str,
        action: ChargePortAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return vcp
                .set_charge_port(vin, access_token, action.port_open())
                .await
                .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
            )
            .await
    }

    pub async fn send_lock_command(
        &mut self,
        vin: &str,
        action: LockAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return match action {
                LockAction::Lock => vcp.lock(vin, access_token).await,
                LockAction::Unlock => vcp.unlock(vin, access_token).await,
            }
            .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
            )
            .await
    }

    pub async fn send_window_command(
        &mut self,
        vin: &str,
        action: WindowAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return match action {
                WindowAction::Vent => vcp.vent_windows(vin, access_token).await,
                WindowAction::Close => vcp.close_windows(vin, access_token).await,
            }
            .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command_with_body(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
                json!({
                    "command": action.command_body_value(),
                    "lat": 0.0,
                    "lon": 0.0,
                }),
            )
            .await
    }

    pub async fn send_sentry_command(
        &mut self,
        vin: &str,
        action: SentryAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return vcp
                .set_sentry_mode(vin, access_token, action.sentry_on())
                .await
                .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command_with_body(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
                json!({ "on": action.sentry_on() }),
            )
            .await
    }

    pub async fn fetch_vehicle_details(
        &self,
        vin: &str,
        access_token: &str,
    ) -> Result<VehicleDetails> {
        self.fleet.get_vehicle_data(vin, access_token).await
    }

    /// Start or stop charging.
    ///
    /// Once a plug session reaches the charge limit the car reports `Complete` and rejects
    /// `charge_start` with reason `complete`, even after the battery has drained below the
    /// limit. In that case the session is restarted by briefly changing the charge limit
    /// (see [`Self::restart_complete_charge_session`]).
    ///
    /// `on_status` receives progress messages while the restart is running.
    pub async fn send_charge_command(
        &mut self,
        vin: &str,
        action: ChargeAction,
        access_token: &str,
        on_status: &(dyn Fn(String) + Send + Sync),
    ) -> ChargeCommandReport {
        if action != ChargeAction::Start {
            return self
                .send_charge_command_once(vin, action, access_token)
                .await
                .map(|()| ChargeCommandResult::Stopped)
                .into();
        }

        match self.send_charge_start_result(vin, access_token).await {
            Err(err) if is_charge_session_complete_reason(&err.to_string()) => {
                self.restart_complete_charge_session(vin, access_token, on_status)
                    .await
            }
            other => other.into(),
        }
    }

    /// Workaround for a `Complete` plug session that refuses `charge_start`.
    ///
    /// 1. Read the live charge limit and battery level (never the cached ones).
    /// 2. Move the limit by one percent (up, or down when already at the maximum).
    /// 3. When the limit was raised, wait for the car to leave `Complete`.
    /// 4. Put the original limit back, retrying on failure. If that still fails the outcome
    ///    carries the limit the car was left at so the caller can tell the user.
    /// 5. Send `charge_start` unless the car was already seen charging.
    async fn restart_complete_charge_session(
        &mut self,
        vin: &str,
        access_token: &str,
        on_status: &(dyn Fn(String) + Send + Sync),
    ) -> ChargeCommandReport {
        on_status("Charge session is complete; checking vehicle state...".into());
        let details = match self.fetch_vehicle_details(vin, access_token).await {
            Ok(details) => details,
            Err(err) => {
                return Err(AppError::Api(format!(
                    "charge complete for this plug session, and reading the vehicle state to \
                     restart it failed: {err}"
                )))
                .into();
            }
        };

        let Some(limit) = details.charge_limit_soc else {
            return Err(AppError::Api(charge_session_complete_message())).into();
        };
        if details.battery_level.is_some_and(|level| level >= limit) {
            return Err(AppError::Api(format!(
                "battery is already at the {limit}% charge limit — raise the limit (b) to charge further"
            )))
            .into();
        }

        let nudged = nudge_charge_limit_percent(limit, details.charge_limit_bounds().max);
        on_status(format!(
            "Restarting charge session (limit {limit}% → {nudged}% → {limit}%)..."
        ));
        if let Err(err) = self.send_charge_limit_command(vin, nudged, access_token).await {
            return Err(err).into();
        }

        // Lowering the limit cannot restart charging; in that case the restore is the raise.
        let mut charging = false;
        if nudged > limit {
            charging = self.wait_until_session_leaves_complete(vin, access_token).await;
        }

        if let Err(err) = self.restore_charge_limit(vin, limit, access_token).await {
            return ChargeCommandReport {
                result: Err(AppError::Api(format!(
                    "charge limit was left at {nudged}% — restoring {limit}% failed ({err}). \
                     Set it back with b."
                ))),
                charge_limit_left_at: Some(nudged),
            };
        }

        if charging {
            return Ok(ChargeCommandResult::AlreadyActive(
                ChargeAlreadyActive::Charging,
            ))
            .into();
        }

        match self.send_charge_start_result(vin, access_token).await {
            Err(err) if is_charge_session_complete_reason(&err.to_string()) => {
                Err(AppError::Api(
                    "vehicle still reports charge complete after resetting the charge limit — \
                     unplug and replug to restart charging"
                        .into(),
                ))
                .into()
            }
            other => other.into(),
        }
    }

    /// Poll vehicle data until `charging_state` is no longer `Complete`.
    /// Returns whether the car was seen actively charging.
    async fn wait_until_session_leaves_complete(&mut self, vin: &str, access_token: &str) -> bool {
        let timing = self.charge_resume_timing;
        for _ in 0..timing.poll_attempts {
            tokio::time::sleep(timing.poll_interval).await;
            let Ok(details) = self.fetch_vehicle_details(vin, access_token).await else {
                continue;
            };
            let state = details.charging_state.as_deref();
            if !is_charge_complete_state(state) {
                return is_actively_charging(state);
            }
        }
        false
    }

    /// Put the original charge limit back; `already_set` counts as success.
    async fn restore_charge_limit(
        &mut self,
        vin: &str,
        limit: u8,
        access_token: &str,
    ) -> Result<()> {
        let timing = self.charge_resume_timing;
        let mut attempt = 1;
        loop {
            match self.send_charge_limit_command(vin, limit, access_token).await {
                Ok(()) => return Ok(()),
                Err(err) if is_already_set_reason(&err.to_string()) => return Ok(()),
                Err(err) if attempt >= timing.restore_attempts => return Err(err),
                Err(_) => {
                    attempt += 1;
                    tokio::time::sleep(timing.restore_retry_delay).await;
                }
            }
        }
    }

    /// `charge_start`; maps already-active vehicle reasons to [`ChargeCommandResult::AlreadyActive`].
    async fn send_charge_start_result(
        &mut self,
        vin: &str,
        access_token: &str,
    ) -> Result<ChargeCommandResult> {
        match self
            .send_charge_command_once(vin, ChargeAction::Start, access_token)
            .await
        {
            Ok(()) => Ok(ChargeCommandResult::Started),
            Err(err) => match parse_charge_already_active(&err.to_string()) {
                Some(kind) => Ok(ChargeCommandResult::AlreadyActive(kind)),
                None => Err(err),
            },
        }
    }

    async fn send_charge_command_once(
        &mut self,
        vin: &str,
        action: ChargeAction,
        access_token: &str,
    ) -> Result<()> {
        if let Some(vcp) = &mut self.vcp {
            return match action {
                ChargeAction::Start => vcp.charge_start(vin, access_token).await,
                ChargeAction::Stop => vcp.charge_stop(vin, access_token).await,
            }
            .map_err(map_vehicle_command_error);
        }

        self.command
            .send_command(
                vin,
                action.command_name(),
                access_token,
                self.proxy_configured,
            )
            .await
    }
}

fn map_vehicle_command_error(err: VehicleCommandError) -> AppError {
    match err {
        VehicleCommandError::KeyNotPaired => AppError::Config(
            "vehicle does not recognize your fleet key; pair via https://tesla.com/_ak/<your_domain>"
                .into(),
        ),
        VehicleCommandError::VehicleUnavailable(message) => AppError::Api(message),
        VehicleCommandError::InvalidKey(message) => AppError::Config(message),
        VehicleCommandError::CommandRejected(reason)
            if is_charge_session_complete_reason(&reason) =>
        {
            AppError::Api(charge_session_complete_message())
        }
        other => AppError::Api(other.to_string()),
    }
}

/// Outcome of a charge start/stop command before UI verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeCommandResult {
    Started,
    Stopped,
    AlreadyActive(ChargeAlreadyActive),
}

/// Result of [`FleetApi::send_charge_command`].
#[derive(Debug)]
pub struct ChargeCommandReport {
    pub result: Result<ChargeCommandResult>,
    /// Set when the charge-session restart changed the charge limit and could not restore it:
    /// the limit the car is now at.
    pub charge_limit_left_at: Option<u8>,
}

impl From<Result<ChargeCommandResult>> for ChargeCommandReport {
    fn from(result: Result<ChargeCommandResult>) -> Self {
        Self {
            result,
            charge_limit_left_at: None,
        }
    }
}

/// Pacing of the charge-session restart workaround.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChargeResumeTiming {
    /// Delay before each vehicle-data poll while waiting for the car to leave `Complete`.
    pub poll_interval: Duration,
    pub poll_attempts: u32,
    /// Total attempts to put the original charge limit back.
    pub restore_attempts: u32,
    pub restore_retry_delay: Duration,
}

impl Default for ChargeResumeTiming {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(2),
            poll_attempts: 5,
            restore_attempts: 3,
            restore_retry_delay: Duration::from_secs(2),
        }
    }
}