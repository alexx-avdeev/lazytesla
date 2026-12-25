//! Headless commands for scripts and desktop widgets.
//!
//! `lazytesla status`, `lazytesla run` and `lazytesla wake` print JSON on stdout and never
//! open the TUI. They use the session the TUI signed in with and never prompt.
//!
//! Every failure is reported as `{"ok": false, "error": "<code>", "message": "..."}` with a
//! non-zero exit status. Codes: `config`, `noauth`, `auth`, `offline`, `http`, `api`,
//! `store`, `error`.

use std::collections::HashMap;

use chrono::Utc;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::api::{
    ChargeAction, ChargeAlreadyActive, ChargePortAction, ClimateAction, ClimateKeeperMode,
    ComfortAction, FleetApi, LockAction, OverheatProtection, Seat, SentryAction, Vehicle,
    VehicleDetails, WindowAction, HIGHEST_CHARGING_AMPS, MAX_CHARGE_LIMIT_PERCENT,
    MAX_SEAT_HEAT_LEVEL, MIN_CHARGE_LIMIT_PERCENT, MIN_CHARGING_AMPS,
};
use crate::auth::oauth::OAuthClient;
use crate::auth::store::{fresh_tokens, TokenStore};
use crate::command::{
    run_command, CommandEvent, CommandOutcome, CommandRequest, CommandSuccess, VehicleCommand,
};
use crate::config::Config;
use crate::error::AppError;
use crate::store::{StoredVehicleCache, VehicleStore};
use crate::vehicle_command::fleet::FleetTransport;

pub const USAGE: &str = "\
lazytesla - manage your Tesla from the terminal

Usage:
  lazytesla                        Open the terminal UI
  lazytesla status                 Print every vehicle and its details as JSON
  lazytesla run <vin> <command>    Send a command; prints JSON progress lines
  lazytesla wake <vin>             Wake a sleeping vehicle
  lazytesla --help | --version

Commands for `run`:
  lock, unlock
  climate-on, climate-off
  seat-heat <seat> <0-3>           seat: front-left (driver), front-right (passenger),
                                   rear-left, rear-center, rear-right
  wheel-heat-on, wheel-heat-off
  defrost-on, defrost-off          max defrost
  climate-keeper <off|keep|dog|camp>
  overheat-protection <off|on|fan>
  charge-start, charge-stop
  charge-limit <percent>
  charge-amps <amps>
  charge-port-open, charge-port-close
  vent-windows, close-windows
  sentry-on, sentry-off

`status` never wakes a vehicle. A car that is online is read directly; a sleeping car is
reported with what it last told Tesla, which can be hours old.
Sign in once with the terminal UI before using the headless commands.
";

/// What the command line asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Invocation {
    Tui,
    Help,
    Version,
    Status,
    Wake { vin: String },
    Run { vin: String, command: VehicleCommand },
}

/// Parse the arguments after the program name.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Invocation, String> {
    let args: Vec<String> = args.into_iter().collect();
    let mut rest = args.iter().map(String::as_str);

    let invocation = match rest.next() {
        None => Invocation::Tui,
        Some("-h" | "--help" | "help") => Invocation::Help,
        Some("-V" | "--version" | "version") => Invocation::Version,
        Some("status") => Invocation::Status,
        Some("wake") => Invocation::Wake {
            vin: parse_vin(rest.next())?,
        },
        Some("run") => {
            let vin = parse_vin(rest.next())?;
            let name = rest.next().ok_or("missing command; see lazytesla --help")?;
            let command = parse_vehicle_command(name, &mut rest)?;
            Invocation::Run { vin, command }
        }
        Some(other) => return Err(format!("unknown command: {other}")),
    };

    match rest.next() {
        Some(extra) => Err(format!("unexpected argument: {extra}")),
        None => Ok(invocation),
    }
}

fn parse_vin(arg: Option<&str>) -> Result<String, String> {
    let vin = arg.ok_or("missing VIN")?;
    if vin.len() == 17 && vin.chars().all(|c| c.is_ascii_alphanumeric()) {
        Ok(vin.to_ascii_uppercase())
    } else {
        Err("VIN must be 17 letters and digits".into())
    }
}

fn parse_vehicle_command<'a>(
    name: &str,
    rest: &mut impl Iterator<Item = &'a str>,
) -> Result<VehicleCommand, String> {
    Ok(match name {
        "lock" => VehicleCommand::Lock(LockAction::Lock),
        "unlock" => VehicleCommand::Lock(LockAction::Unlock),
        "climate-on" => VehicleCommand::Climate(ClimateAction::Start),
        "climate-off" => VehicleCommand::Climate(ClimateAction::Stop),
        "charge-start" => VehicleCommand::Charge(ChargeAction::Start),
        "charge-stop" => VehicleCommand::Charge(ChargeAction::Stop),
        "vent-windows" => VehicleCommand::Window(WindowAction::Vent),
        "close-windows" => VehicleCommand::Window(WindowAction::Close),
        "sentry-on" => VehicleCommand::Sentry(SentryAction::Enable),
        "sentry-off" => VehicleCommand::Sentry(SentryAction::Disable),
        "charge-limit" => {
            let percent = rest
                .next()
                .and_then(|value| value.trim_end_matches('%').parse::<u8>().ok())
                .filter(|p| (MIN_CHARGE_LIMIT_PERCENT..=MAX_CHARGE_LIMIT_PERCENT).contains(p))
                .ok_or_else(|| {
                    format!(
                        "charge-limit needs a percent from {MIN_CHARGE_LIMIT_PERCENT} to \
                         {MAX_CHARGE_LIMIT_PERCENT}"
                    )
                })?;
            VehicleCommand::SetChargeLimit { percent }
        }
        "wheel-heat-on" => comfort(ComfortAction::SteeringWheelHeat(true)),
        "wheel-heat-off" => comfort(ComfortAction::SteeringWheelHeat(false)),
        "defrost-on" => comfort(ComfortAction::MaxDefrost(true)),
        "defrost-off" => comfort(ComfortAction::MaxDefrost(false)),
        "seat-heat" => {
            let seat = rest.next().and_then(Seat::from_slug).ok_or(
                "seat-heat needs a seat: front-left, front-right, rear-left, rear-center \
                 or rear-right",
            )?;
            let level = rest
                .next()
                .and_then(|value| value.parse::<u8>().ok())
                .filter(|level| *level <= MAX_SEAT_HEAT_LEVEL)
                .ok_or_else(|| {
                    format!("seat-heat needs a level from 0 (off) to {MAX_SEAT_HEAT_LEVEL}")
                })?;
            comfort(ComfortAction::SeatHeat { seat, level })
        }
        "climate-keeper" => comfort(ComfortAction::Keeper(
            rest.next()
                .and_then(ClimateKeeperMode::from_slug)
                .ok_or("climate-keeper needs a mode: off, keep, dog or camp")?,
        )),
        "overheat-protection" => comfort(ComfortAction::OverheatProtection(
            rest.next()
                .and_then(OverheatProtection::from_slug)
                .ok_or("overheat-protection needs a mode: off, on or fan")?,
        )),
        "charge-port-open" => VehicleCommand::ChargePort(ChargePortAction::Open),
        "charge-port-close" => VehicleCommand::ChargePort(ChargePortAction::Close),
        "charge-amps" => {
            let amps = rest
                .next()
                .and_then(|value| value.trim_end_matches(['A', 'a']).parse::<u8>().ok())
                .filter(|a| (MIN_CHARGING_AMPS..=HIGHEST_CHARGING_AMPS).contains(a))
                .ok_or_else(|| {
                    format!(
                        "charge-amps needs a number of amps from {MIN_CHARGING_AMPS} to \
                         {HIGHEST_CHARGING_AMPS}"
                    )
                })?;
            VehicleCommand::SetChargingAmps { amps }
        }
        other => return Err(format!("unknown vehicle command: {other}")),
    })
}

fn comfort(action: ComfortAction) -> VehicleCommand {
    VehicleCommand::Comfort(action)
}

/// A failure with a stable code that callers can branch on.
#[derive(Debug, Clone, PartialEq)]
pub struct CliError {
    pub code: &'static str,
    pub message: String,
}

impl CliError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "ok": false, "error": self.code, "message": self.message })
    }
}

impl From<AppError> for CliError {
    fn from(err: AppError) -> Self {
        let code = match &err {
            AppError::Config(_) => "config",
            AppError::Auth(_) | AppError::StateMismatch | AppError::LoginTimeout => "auth",
            AppError::Http(http) if http.is_connect() || http.is_timeout() => "offline",
            AppError::Http(_) => "http",
            AppError::Api(_) => "api",
            AppError::Store(_) | AppError::Io(_) => "store",
            AppError::Callback(_) => "error",
        };
        Self::new(code, err.to_string())
    }
}

/// The access token of the signed-in session, refreshed if it has expired.
async fn access_token(config: &Config) -> Result<String, CliError> {
    let oauth = OAuthClient::new(config.clone());
    let store = TokenStore::new()?;
    match fresh_tokens(&oauth, &store).await? {
        Some(tokens) => Ok(tokens.access_token),
        None => Err(CliError::new(
            "noauth",
            "not signed in; run lazytesla and sign in first",
        )),
    }
}

/// `lazytesla status`: every vehicle with its details, without waking any of them.
///
/// A car that is online is read directly. A car that is asleep or offline is answered from
/// what it last reported to Tesla (`vehicle_data_cached`). Each vehicle says where its
/// details came from in `details_source`: `live`, `cached` (Tesla's cache) or `saved`
/// (our own last copy, when Tesla had nothing newer).
pub async fn status(config: &Config) -> Result<Value, CliError> {
    let token = access_token(config).await?;
    let api = FleetApi::from_config(config)?;
    let vehicles = api.list_vehicles(config, &token).await?;

    let store = VehicleStore::new()?;
    let saved = store.load().ok().flatten();
    let saved_details = saved.as_ref().map(|c| c.details.clone()).unwrap_or_default();

    let mut fetched = HashMap::new();
    for vehicle in &vehicles {
        let Some(mut details) = api.fetch_details(vehicle, &token).await else {
            continue;
        };
        match saved_details.get(&vehicle.vin) {
            // Our own last live read is newer than Tesla's cache: keep it.
            Some(previous) if details.is_older_than(previous) => continue,
            Some(previous) if details.cached => details.fill_missing_from(previous),
            _ => {}
        }
        fetched.insert(vehicle.vin.clone(), details);
    }

    let report = build_status(&vehicles, &fetched, &saved_details);

    if !vehicles.is_empty() {
        let mut details = saved_details;
        details.extend(fetched);
        let details_refreshed_at = details.values().map(|d| d.fetched_at).max();
        let _ = store.save(&StoredVehicleCache {
            selected_vehicle: saved.as_ref().map(|c| c.selected_vehicle).unwrap_or(0),
            details_refreshed_at,
            vehicles,
            details,
            saved_at: Utc::now(),
        });
    }

    Ok(report)
}

/// The `status` document: the details just fetched where there are any, else the saved ones.
pub fn build_status(
    vehicles: &[Vehicle],
    fetched: &HashMap<String, VehicleDetails>,
    saved: &HashMap<String, VehicleDetails>,
) -> Value {
    let vehicles: Vec<Value> = vehicles
        .iter()
        .map(|vehicle| {
            let (details, source) = match (fetched.get(&vehicle.vin), saved.get(&vehicle.vin)) {
                (Some(details), _) if details.cached => (Some(details), "cached"),
                (Some(details), _) => (Some(details), "live"),
                (None, Some(details)) => (Some(details), "saved"),
                (None, None) => (None, "none"),
            };
            json!({
                "vin": vehicle.vin,
                "display_name": vehicle.display_name,
                "state": vehicle.state,
                "in_service": vehicle.in_service,
                "details_source": source,
                "details_fresh": source == "live",
                "details": details,
            })
        })
        .collect();

    json!({ "ok": true, "fetched_at": Utc::now(), "vehicles": vehicles })
}

/// `lazytesla wake`: wake the vehicle and wait until it is online.
pub async fn wake(config: &Config, vin: &str) -> Result<Value, CliError> {
    let token = access_token(config).await?;
    FleetTransport::new(config.audience.clone())
        .wake_up(vin, &token)
        .await
        .map_err(|err| CliError::new("api", err.to_string()))?;
    Ok(json!({ "ok": true, "vin": vin, "state": "online" }))
}

/// `lazytesla run`: send one command, calling `emit` with a JSON line for each progress
/// message and a last one for the result. Returns whether the command succeeded.
pub async fn run(
    config: &Config,
    vin: &str,
    command: VehicleCommand,
    emit: &mut dyn FnMut(Value),
) -> bool {
    let token = match access_token(config).await {
        Ok(token) => token,
        Err(err) => {
            emit(finished_error(&err));
            return false;
        }
    };

    emit(json!({ "event": "status", "message": command.pending_message() }));

    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(run_command(
        CommandRequest {
            config: config.clone(),
            access_token: token,
            vin: vin.to_string(),
            command,
        },
        tx,
    ));

    while let Some(event) = rx.recv().await {
        match event {
            CommandEvent::Status { message } => {
                emit(json!({ "event": "status", "message": message }));
            }
            CommandEvent::Finished(outcome) => {
                let (line, ok) = finished_line(outcome);
                emit(line);
                return ok;
            }
        }
    }

    emit(finished_error(&CliError::new(
        "error",
        "command ended without a result",
    )));
    false
}

fn finished_error(err: &CliError) -> Value {
    json!({ "event": "finished", "ok": false, "error": err.code, "message": err.message })
}

/// The last line `run` prints for `outcome`, and whether it was a success.
pub fn finished_line(outcome: CommandOutcome) -> (Value, bool) {
    let (mut line, ok) = match outcome.result {
        Ok(success) => (
            json!({
                "event": "finished",
                "ok": true,
                "message": success_message(&outcome.command, &success),
            }),
            true,
        ),
        Err(err) => (finished_error(&CliError::from(err)), false),
    };
    if let Some(percent) = outcome.charge_limit_left_at {
        line["charge_limit_left_at"] = json!(percent);
    }
    (line, ok)
}

fn success_message(command: &VehicleCommand, success: &CommandSuccess) -> String {
    if let CommandSuccess::ChargeVerified {
        kind, is_charging, ..
    } = success
    {
        return match (kind, is_charging) {
            (ChargeAlreadyActive::Requested, true) => {
                "Charge was already requested; vehicle is charging"
            }
            (ChargeAlreadyActive::Requested, false) => {
                "Charge was already requested, but vehicle is not charging yet"
            }
            (ChargeAlreadyActive::Charging, true) => "Vehicle is charging",
            (ChargeAlreadyActive::Charging, false) => {
                "Vehicle reported already charging, but state is not charging yet"
            }
        }
        .into();
    }

    match command {
        VehicleCommand::Climate(ClimateAction::Start) => "Climate turned on".into(),
        VehicleCommand::Climate(ClimateAction::Stop) => "Climate turned off".into(),
        VehicleCommand::Lock(LockAction::Lock) => "Vehicle locked".into(),
        VehicleCommand::Lock(LockAction::Unlock) => "Vehicle unlocked".into(),
        VehicleCommand::Window(WindowAction::Vent) => "Windows vented".into(),
        VehicleCommand::Window(WindowAction::Close) => "Windows closed".into(),
        VehicleCommand::Sentry(SentryAction::Enable) => "Sentry Mode enabled".into(),
        VehicleCommand::Sentry(SentryAction::Disable) => "Sentry Mode disabled".into(),
        VehicleCommand::Charge(ChargeAction::Start) => "Charging started".into(),
        VehicleCommand::Charge(ChargeAction::Stop) => "Charging stopped".into(),
        VehicleCommand::SetClimateTemp { .. } => "Climate temperature set".into(),
        VehicleCommand::SetChargeLimit { percent } => format!("Charge limit set to {percent}%"),
        VehicleCommand::SetChargingAmps { amps } => format!("Charging current set to {amps} A"),
        VehicleCommand::Comfort(action) => action.success_message(),
        VehicleCommand::ChargePort(ChargePortAction::Open) => "Charge port opened".into(),
        VehicleCommand::ChargePort(ChargePortAction::Close) => "Charge port closed".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIN: &str = "5YJSA111111111111";

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn vehicle(vin: &str, state: &str) -> Vehicle {
        Vehicle {
            id: "1".into(),
            vin: vin.into(),
            display_name: "Car".into(),
            state: state.into(),
            in_service: false,
        }
    }

    fn details(vin: &str, battery: u8) -> VehicleDetails {
        serde_json::from_value(json!({
            "vin": vin, "display_name": "Car", "state": "online", "in_service": false,
            "battery_level": battery, "charging_state": null, "battery_range": null,
            "charge_limit_soc": null, "locked": null, "odometer": null, "car_version": null,
            "inside_temp": null, "outside_temp": null, "climate_on": null,
            "driver_temp_setting": null, "passenger_temp_setting": null,
            "min_avail_temp_celsius": null, "max_avail_temp_celsius": null,
            "temperature_units": null, "fetched_at": "2026-12-21T00:00:00Z",
        }))
        .unwrap()
    }

    #[test]
    fn no_arguments_opens_the_tui() {
        assert_eq!(parse_args(args(&[])), Ok(Invocation::Tui));
    }

    #[test]
    fn parses_headless_commands() {
        assert_eq!(parse_args(args(&["status"])), Ok(Invocation::Status));
        assert_eq!(parse_args(args(&["--help"])), Ok(Invocation::Help));
        assert_eq!(
            parse_args(args(&["wake", "5yjsa111111111111"])),
            Ok(Invocation::Wake { vin: VIN.into() })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "unlock"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::Lock(LockAction::Unlock),
            })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "charge-limit", "80%"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::SetChargeLimit { percent: 80 },
            })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "charge-amps", "16A"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::SetChargingAmps { amps: 16 },
            })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "seat-heat", "driver", "3"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::Comfort(ComfortAction::SeatHeat {
                    seat: Seat::FrontLeft,
                    level: 3,
                }),
            })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "climate-keeper", "dog"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::Comfort(ComfortAction::Keeper(ClimateKeeperMode::Dog)),
            })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "overheat-protection", "fan"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::Comfort(ComfortAction::OverheatProtection(
                    OverheatProtection::FanOnly
                )),
            })
        );
        assert_eq!(
            parse_args(args(&["run", VIN, "charge-port-open"])),
            Ok(Invocation::Run {
                vin: VIN.into(),
                command: VehicleCommand::ChargePort(ChargePortAction::Open),
            })
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        assert!(parse_args(args(&["frobnicate"])).is_err());
        assert!(parse_args(args(&["status", "extra"])).is_err());
        assert!(parse_args(args(&["run", "short", "lock"])).is_err());
        assert!(parse_args(args(&["run", VIN])).is_err());
        assert!(parse_args(args(&["run", VIN, "explode"])).is_err());
        assert!(parse_args(args(&["run", VIN, "charge-limit"])).is_err());
        assert!(parse_args(args(&["run", VIN, "charge-amps"])).is_err());
        assert!(parse_args(args(&["run", VIN, "seat-heat", "trunk", "1"])).is_err());
        assert!(parse_args(args(&["run", VIN, "seat-heat", "driver", "4"])).is_err());
        assert!(parse_args(args(&["run", VIN, "climate-keeper", "cat"])).is_err());
        assert!(parse_args(args(&["run", VIN, "charge-amps", "2"])).is_err());
        assert!(parse_args(args(&["run", VIN, "charge-amps", "200"])).is_err());
        assert!(parse_args(args(&["run", VIN, "charge-limit", "20"])).is_err());
        assert!(parse_args(args(&["run", VIN, "lock", "extra"])).is_err());
    }

    #[test]
    fn status_says_where_each_cars_details_came_from() {
        let live = "5YJSA111111111111";
        let cached = "5YJSA222222222222";
        let saved_only = "5YJSA333333333333";
        let unknown = "5YJSA444444444444";
        let vehicles = [
            vehicle(live, "online"),
            vehicle(cached, "asleep"),
            vehicle(saved_only, "offline"),
            vehicle(unknown, "asleep"),
        ];
        let mut from_tesla_cache = details(cached, 64);
        from_tesla_cache.cached = true;
        let fetched = HashMap::from([
            (live.to_string(), details(live, 71)),
            (cached.to_string(), from_tesla_cache),
        ]);
        let saved = HashMap::from([
            (live.to_string(), details(live, 50)),
            (saved_only.to_string(), details(saved_only, 33)),
        ]);

        let report = build_status(&vehicles, &fetched, &saved);
        let list = report["vehicles"].as_array().unwrap();

        assert_eq!(report["ok"], true);
        assert_eq!(list[0]["details_source"], "live");
        assert_eq!(list[0]["details_fresh"], true);
        assert_eq!(list[0]["details"]["battery_level"], 71);
        assert_eq!(list[1]["details_source"], "cached");
        assert_eq!(list[1]["details_fresh"], false);
        assert_eq!(list[1]["details"]["battery_level"], 64);
        assert_eq!(list[2]["details_source"], "saved");
        assert_eq!(list[2]["details"]["battery_level"], 33);
        assert_eq!(list[3]["details_source"], "none");
        assert!(list[3]["details"].is_null());
    }

    #[test]
    fn finished_line_reports_success_and_failure() {
        let command = VehicleCommand::Lock(LockAction::Lock);
        let (line, ok) = finished_line(CommandOutcome::new(
            VIN,
            command.clone(),
            Ok(CommandSuccess::Done),
        ));
        assert!(ok);
        assert_eq!(line["message"], "Vehicle locked");

        let mut failed = CommandOutcome::new(VIN, command, Err(AppError::Api("nope".into())));
        failed.charge_limit_left_at = Some(81);
        let (line, ok) = finished_line(failed);
        assert!(!ok);
        assert_eq!(line["error"], "api");
        assert_eq!(line["charge_limit_left_at"], 81);
    }
}
