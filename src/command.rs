//! One pipeline for every vehicle command.
//!
//! The UI builds a [`CommandRequest`], a spawned task runs it with [`run_command`], and
//! progress and the result come back as [`CommandEvent`]s on a single channel, where
//! [`crate::app::App::apply_command_event`] applies them.
//!
//! Adding a command means: a [`VehicleCommand`] variant, its [`VehicleCommand::pending_message`],
//! an arm in [`execute`], and an arm in `App::apply_command_success`.

use std::time::Duration;

use tokio::sync::mpsc::UnboundedSender;

use crate::api::{
    format_temp, is_actively_charging, ChargeAction, ChargeAlreadyActive, ChargeCommandResult,
    ChargePortAction, ComfortAction,
    ClimateAction, FleetApi, LockAction, SentryAction, VehicleDetails, WindowAction,
};
use crate::config::Config;
use crate::lock::{FileLock, COMMAND_LOCK};
use crate::error::Result;

/// Delay after "already requested/charging" before re-fetching vehicle data.
const CHARGE_VERIFY_DELAY: Duration = Duration::from_secs(2);

/// A command the UI can send to a vehicle.
#[derive(Debug, Clone, PartialEq)]
pub enum VehicleCommand {
    Climate(ClimateAction),
    Lock(LockAction),
    Window(WindowAction),
    Sentry(SentryAction),
    Charge(ChargeAction),
    SetClimateTemp {
        driver_celsius: f64,
        passenger_celsius: f64,
        /// Target in the vehicle's display unit, for status text and the cached setting.
        display_temp: f64,
        temperature_unit: String,
    },
    SetChargeLimit {
        percent: u8,
    },
    SetChargingAmps {
        amps: u8,
    },
    ChargePort(ChargePortAction),
    Comfort(ComfortAction),
}

impl VehicleCommand {
    /// Status line shown while the command is running.
    pub fn pending_message(&self) -> String {
        match self {
            Self::Climate(ClimateAction::Start) => "Turning climate on...".into(),
            Self::Climate(ClimateAction::Stop) => "Turning climate off...".into(),
            Self::Lock(LockAction::Lock) => "Locking vehicle...".into(),
            Self::Lock(LockAction::Unlock) => "Unlocking vehicle...".into(),
            Self::Window(WindowAction::Vent) => "Venting windows...".into(),
            Self::Window(WindowAction::Close) => "Closing windows...".into(),
            Self::Sentry(SentryAction::Enable) => "Enabling Sentry Mode...".into(),
            Self::Sentry(SentryAction::Disable) => "Disabling Sentry Mode...".into(),
            Self::Charge(ChargeAction::Start) => "Starting charge...".into(),
            Self::Charge(ChargeAction::Stop) => "Stopping charge...".into(),
            Self::SetClimateTemp {
                display_temp,
                temperature_unit,
                ..
            } => format!(
                "Setting climate to {}°{temperature_unit}...",
                format_temp(*display_temp),
            ),
            Self::SetChargeLimit { percent } => {
                format!("Setting charge limit to {percent}%...")
            }
            Self::SetChargingAmps { amps } => format!("Setting charging current to {amps} A..."),
            Self::ChargePort(ChargePortAction::Open) => "Opening charge port...".into(),
            Self::ChargePort(ChargePortAction::Close) => "Closing charge port...".into(),
            Self::Comfort(action) => action.pending_message(),
        }
    }
}

/// Everything a background task needs to run one command.
#[derive(Debug, Clone)]
pub struct CommandRequest {
    pub config: Config,
    pub access_token: String,
    pub vin: String,
    pub command: VehicleCommand,
}

/// Message from a running command back to the UI.
#[derive(Debug)]
pub enum CommandEvent {
    /// Intermediate status while the command is still running.
    Status { message: String },
    Finished(CommandOutcome),
}

#[derive(Debug)]
pub struct CommandOutcome {
    pub vin: String,
    pub command: VehicleCommand,
    pub result: Result<CommandSuccess>,
    /// Set when restarting a complete charge session changed the charge limit and could not
    /// restore it: the limit the car is now at. Can accompany an error.
    pub charge_limit_left_at: Option<u8>,
}

impl CommandOutcome {
    pub fn new(vin: impl Into<String>, command: VehicleCommand, result: Result<CommandSuccess>) -> Self {
        Self {
            vin: vin.into(),
            command,
            result,
            charge_limit_left_at: None,
        }
    }
}

#[derive(Debug)]
pub enum CommandSuccess {
    /// The vehicle accepted the command as requested.
    Done,
    /// `charge_start` found charging already active or requested; vehicle data was re-fetched
    /// after a short wait to see what actually happened.
    ChargeVerified {
        kind: ChargeAlreadyActive,
        is_charging: bool,
        details: Option<Box<VehicleDetails>>,
    },
}

/// Run `request` and report on `tx`. Always ends with exactly one [`CommandEvent::Finished`].
///
/// Commands run one at a time across every lazytesla process: signed commands carry a
/// per-session counter kept in `session_cache.json`, and two writers would replay or lose it.
pub async fn run_command(request: CommandRequest, tx: UnboundedSender<CommandEvent>) {
    // Best effort: a config directory that cannot be locked should not block the command.
    let _lock = FileLock::acquire_async(COMMAND_LOCK).await.ok();
    let (result, charge_limit_left_at) = execute(&request, &tx).await;
    let _ = tx.send(CommandEvent::Finished(CommandOutcome {
        vin: request.vin,
        command: request.command,
        result,
        charge_limit_left_at,
    }));
}

async fn execute(
    request: &CommandRequest,
    tx: &UnboundedSender<CommandEvent>,
) -> (Result<CommandSuccess>, Option<u8>) {
    let mut api = match FleetApi::from_config(&request.config) {
        Ok(api) => api,
        Err(err) => return (Err(err), None),
    };
    let vin = request.vin.as_str();
    let token = request.access_token.as_str();

    let result = match &request.command {
        VehicleCommand::Climate(action) => api.send_climate_command(vin, *action, token).await,
        VehicleCommand::Lock(action) => api.send_lock_command(vin, *action, token).await,
        VehicleCommand::Window(action) => api.send_window_command(vin, *action, token).await,
        VehicleCommand::Sentry(action) => api.send_sentry_command(vin, *action, token).await,
        VehicleCommand::SetClimateTemp {
            driver_celsius,
            passenger_celsius,
            ..
        } => {
            api.send_climate_temp_command(vin, *driver_celsius, *passenger_celsius, token)
                .await
        }
        VehicleCommand::SetChargeLimit { percent } => {
            api.send_charge_limit_command(vin, *percent, token).await
        }
        VehicleCommand::SetChargingAmps { amps } => {
            api.send_charging_amps_command(vin, *amps, token).await
        }
        VehicleCommand::ChargePort(action) => {
            api.send_charge_port_command(vin, *action, token).await
        }
        VehicleCommand::Comfort(action) => api.send_comfort_command(vin, *action, token).await,
        VehicleCommand::Charge(action) => {
            return execute_charge(&mut api, vin, token, *action, tx).await;
        }
    };

    (result.map(|()| CommandSuccess::Done), None)
}

async fn execute_charge(
    api: &mut FleetApi,
    vin: &str,
    token: &str,
    action: ChargeAction,
    tx: &UnboundedSender<CommandEvent>,
) -> (Result<CommandSuccess>, Option<u8>) {
    let send_status = |message: String| {
        let _ = tx.send(CommandEvent::Status { message });
    };
    let report = api
        .send_charge_command(vin, action, token, &send_status)
        .await;
    let charge_limit_left_at = report.charge_limit_left_at;

    let result = match report.result {
        Err(err) => Err(err),
        Ok(ChargeCommandResult::Started | ChargeCommandResult::Stopped) => {
            Ok(CommandSuccess::Done)
        }
        Ok(ChargeCommandResult::AlreadyActive(kind)) => {
            send_status(kind.status_message().into());
            tokio::time::sleep(CHARGE_VERIFY_DELAY).await;

            let details = api
                .fetch_vehicle_details(vin, token)
                .await
                .ok()
                .map(Box::new);
            let is_charging = details
                .as_ref()
                .map(|d| is_actively_charging(d.charging_state.as_deref()))
                .unwrap_or(false);

            Ok(CommandSuccess::ChargeVerified {
                kind,
                is_charging,
                details,
            })
        }
    };

    (result, charge_limit_left_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_messages_describe_the_command() {
        assert_eq!(
            VehicleCommand::Lock(LockAction::Unlock).pending_message(),
            "Unlocking vehicle..."
        );
        assert_eq!(
            VehicleCommand::SetChargeLimit { percent: 80 }.pending_message(),
            "Setting charge limit to 80%..."
        );
        assert_eq!(
            VehicleCommand::SetChargingAmps { amps: 16 }.pending_message(),
            "Setting charging current to 16 A..."
        );
        assert_eq!(
            VehicleCommand::SetClimateTemp {
                driver_celsius: 22.0,
                passenger_celsius: 22.0,
                display_temp: 72.0,
                temperature_unit: "F".into(),
            }
            .pending_message(),
            "Setting climate to 72°F..."
        );
    }
}
