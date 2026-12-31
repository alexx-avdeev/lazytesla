use std::collections::HashMap;

use chrono::{DateTime, Utc};

use crate::api::{
    celsius_to_setting_display,
    clamp_charge_limit,
    clamp_charging_amps,
    clamp_setting_display,
    format_temp,
    parse_charge_limit,
    parse_charging_amps,
    parse_display_temperature,
    round_celsius_for_api,
    ChargeAction,
    ChargeAlreadyActive,
    ChargePortAction,
    ClimateAction,
    FleetApi,
    LockAction,
    SentryAction,
    Vehicle,
    VehicleDetails,
    VehicleRefreshResult,
    WindowAction,
};
use crate::comfort_menu::{self, ComfortRow};
use crate::help_menu::{HelpEntry, HomeCommand, HELP_ENTRIES};
use crate::auth::oauth::{OAuthClient, TokenSet};
use crate::auth::store::{fresh_tokens, StoredTokens, TokenStore};
use crate::command::{CommandEvent, CommandOutcome, CommandRequest, CommandSuccess, VehicleCommand};
use crate::config::Config;
use crate::error::{AppError, Result};
use crate::store::{StoredVehicleCache, VehicleStore};

const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
const SPINNER_FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Auth,
    Home,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStatus {
    NotAuthenticated,
    WaitingForBrowser,
    ExchangingToken,
    Authenticated,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VehiclesStatus {
    Idle,
    Loading,
    Loaded,
    Error(String),
}

pub struct App {
    pub screen: Screen,
    pub auth_status: AuthStatus,
    pub tokens: Option<StoredTokens>,
    pub status_message: String,
    pub vehicles: Vec<Vehicle>,
    pub vehicles_status: VehiclesStatus,
    pub vehicle_details_cache: HashMap<String, VehicleDetails>,
    pub details_refreshed_at: Option<DateTime<Utc>>,
    pub selected_vehicle: usize,
    pub refresh_spinner_frame: usize,
    pub temp_input: Option<String>,
    pub charge_limit_input: Option<String>,
    pub charging_amps_input: Option<String>,
    /// Selected row of the climate comfort screen; `None` when closed.
    pub comfort_selection: Option<usize>,
    /// Selected index in the `?` help modal; `None` when closed.
    pub help_selection: Option<usize>,
    pending_commands: u32,
    config: Config,
    oauth: OAuthClient,
    token_store: TokenStore,
    vehicle_store: VehicleStore,
    pending_state: Option<String>,
}

impl App {
    pub async fn new(config: Config) -> Result<Self> {
        let oauth = OAuthClient::new(config.clone());
        let token_store = TokenStore::new()?;
        let vehicle_store = VehicleStore::new()?;

        let mut app = Self {
            screen: Screen::Auth,
            auth_status: AuthStatus::NotAuthenticated,
            tokens: None,
            status_message: "Press Enter to sign in with Tesla".into(),
            vehicles: Vec::new(),
            vehicles_status: VehiclesStatus::Idle,
            vehicle_details_cache: HashMap::new(),
            details_refreshed_at: None,
            selected_vehicle: 0,
            refresh_spinner_frame: 0,
            temp_input: None,
            charge_limit_input: None,
            charging_amps_input: None,
            comfort_selection: None,
            help_selection: None,
            pending_commands: 0,
            config,
            oauth,
            token_store,
            vehicle_store,
            pending_state: None,
        };

        app.try_restore_session().await?;
        Ok(app)
    }

    pub fn is_authenticated(&self) -> bool {
        self.screen == Screen::Home && self.tokens.is_some()
    }

    pub fn selected_vehicle(&self) -> Option<&Vehicle> {
        self.vehicles.get(self.selected_vehicle)
    }

    pub fn selected_vehicle_details(&self) -> Option<&VehicleDetails> {
        let vehicle = self.selected_vehicle()?;
        self.vehicle_details_cache.get(&vehicle.vin)
    }

    async fn try_restore_session(&mut self) -> Result<()> {
        self.status_message = "Restoring session...".into();
        self.auth_status = AuthStatus::ExchangingToken;

        let Some(stored) = fresh_tokens(&self.oauth, &self.token_store).await? else {
            self.status_message = "Press Enter to sign in with Tesla".into();
            self.auth_status = AuthStatus::NotAuthenticated;
            return Ok(());
        };
        let tokens = TokenSet {
            access_token: stored.access_token,
            refresh_token: stored.refresh_token,
            expires_at: stored.expires_at,
        };

        self.set_authenticated(tokens).await?;
        Ok(())
    }

    pub fn start_login(&mut self) -> Result<(String, u16, String)> {
        if self.auth_status == AuthStatus::WaitingForBrowser {
            return Err(AppError::Auth("login already in progress".into()));
        }

        let state = OAuthClient::generate_state();
        let url = self.oauth.authorize_url(&state);
        self.pending_state = Some(state.clone());
        self.auth_status = AuthStatus::WaitingForBrowser;
        self.status_message =
            "Browser opened. Complete login in your browser, then return here.".into();

        Ok((url, self.config.callback_port, state))
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub async fn set_authenticated(&mut self, tokens: TokenSet) -> Result<()> {
        let stored = StoredTokens::from(tokens);
        self.token_store.save(&stored)?;
        self.tokens = Some(stored);
        self.screen = Screen::Home;
        self.auth_status = AuthStatus::Authenticated;
        self.load_cached_vehicles()?;
        self.status_message = if self.vehicles.is_empty() {
            "Signed in successfully. Loading vehicles...".into()
        } else {
            format!(
                "Signed in. Showing {} cached vehicle(s). Refreshing...",
                self.vehicles.len()
            )
        };
        Ok(())
    }

    fn clear_vehicle_data(&mut self) {
        self.vehicles.clear();
        self.vehicle_details_cache.clear();
        self.details_refreshed_at = None;
        self.selected_vehicle = 0;
        self.vehicles_status = VehiclesStatus::Idle;
    }

    pub fn begin_vehicle_refresh(&mut self) {
        if matches!(self.vehicles_status, VehiclesStatus::Loading) {
            return;
        }
        self.vehicles_status = VehiclesStatus::Loading;
        self.refresh_spinner_frame = 0;
        self.status_message = "Refreshing vehicles and details...".into();
    }

    pub fn tick_spinner(&mut self) {
        if self.shows_spinner() {
            self.refresh_spinner_frame = (self.refresh_spinner_frame + 1) % SPINNER_FRAMES.len();
        }
    }

    pub fn refresh_spinner(&self) -> &'static str {
        SPINNER_FRAMES[self.refresh_spinner_frame % SPINNER_FRAMES.len()]
    }

    pub fn shows_spinner(&self) -> bool {
        self.is_refreshing() || self.pending_commands > 0
    }

    pub fn is_refreshing(&self) -> bool {
        matches!(self.vehicles_status, VehiclesStatus::Loading)
    }

    fn begin_async_command(&mut self) {
        self.pending_commands += 1;
        self.refresh_spinner_frame = 0;
    }

    fn end_async_command(&mut self) {
        self.pending_commands = self.pending_commands.saturating_sub(1);
    }

    pub fn has_cached_vehicles(&self) -> bool {
        !self.vehicles.is_empty()
    }

    pub fn apply_vehicle_refresh(&mut self, result: Result<VehicleRefreshResult>) {
        match result {
            Ok(refresh) => {
                if !self.vehicles.is_empty() {
                    let selected_vin = self
                        .vehicles
                        .get(self.selected_vehicle)
                        .map(|vehicle| vehicle.vin.clone());
                    if let Some(vin) = selected_vin {
                        self.selected_vehicle = refresh
                            .vehicles
                            .iter()
                            .position(|vehicle| vehicle.vin == vin)
                            .unwrap_or(0);
                    }
                } else {
                    self.selected_vehicle = 0;
                }

                // Tesla's cache lacks a few fields, and a car can have no details at all
                // this time: keep what was known rather than blanking it.
                let mut details = refresh.details;
                for (vin, previous) in std::mem::take(&mut self.vehicle_details_cache) {
                    match details.get_mut(&vin) {
                        Some(detail) if detail.is_older_than(&previous) => *detail = previous,
                        Some(detail) if detail.cached => detail.fill_missing_from(&previous),
                        Some(_) => {}
                        None => {
                            if refresh.vehicles.iter().any(|vehicle| vehicle.vin == vin) {
                                details.insert(vin, previous);
                            }
                        }
                    }
                }

                self.vehicles = refresh.vehicles;
                self.vehicle_details_cache = details;
                self.details_refreshed_at = self
                    .vehicle_details_cache
                    .values()
                    .map(|detail| detail.fetched_at)
                    .max();
                self.vehicles_status = VehiclesStatus::Loaded;
                self.status_message = if self.vehicles.is_empty() {
                    "No vehicles found on this account".into()
                } else {
                    format!(
                        "Loaded {} vehicle(s), {} detail cache entries",
                        self.vehicles.len(),
                        self.vehicle_details_cache.len()
                    )
                };
                let _ = self.save_cached_vehicles();
            }
            Err(err) => {
                if self.vehicles.is_empty() {
                    self.vehicles_status = VehiclesStatus::Error(err.to_string());
                } else {
                    self.vehicles_status = VehiclesStatus::Loaded;
                }
                self.status_message = format!("Refresh failed: {err}");
            }
        }
    }

    fn load_cached_vehicles(&mut self) -> Result<()> {
        let Some(cache) = self.vehicle_store.load()? else {
            return Ok(());
        };

        self.vehicles = cache.vehicles;
        self.vehicle_details_cache = cache.details;
        self.details_refreshed_at = cache.details_refreshed_at;
        self.selected_vehicle = cache
            .selected_vehicle
            .min(self.vehicles.len().saturating_sub(1));
        if !self.vehicles.is_empty() {
            self.vehicles_status = VehiclesStatus::Loaded;
        }
        Ok(())
    }

    fn save_cached_vehicles(&self) -> Result<()> {
        if self.vehicles.is_empty() {
            return Ok(());
        }

        self.vehicle_store.save(&StoredVehicleCache {
            vehicles: self.vehicles.clone(),
            details: self.vehicle_details_cache.clone(),
            selected_vehicle: self.selected_vehicle,
            details_refreshed_at: self.details_refreshed_at,
            saved_at: Utc::now(),
        })
    }

    pub fn vehicle_load_request(&self) -> Option<VehicleLoadRequest> {
        let access_token = self.tokens.as_ref()?.access_token.clone();
        Some(VehicleLoadRequest {
            config: self.config.clone(),
            access_token,
        })
    }

    /// Build a request to run `command` on the selected vehicle.
    fn command_request(&self, command: VehicleCommand) -> Option<CommandRequest> {
        let vehicle = self.selected_vehicle()?;
        let access_token = self.tokens.as_ref()?.access_token.clone();

        Some(CommandRequest {
            config: self.config.clone(),
            access_token,
            vin: vehicle.vin.clone(),
            command,
        })
    }

    pub fn climate_toggle_request(&self) -> Option<CommandRequest> {
        let climate_on = self
            .selected_vehicle_details()
            .and_then(|details| details.climate_on);
        self.command_request(VehicleCommand::Climate(ClimateAction::from_climate_on(
            climate_on,
        )))
    }

    pub fn lock_toggle_request(&self) -> Option<CommandRequest> {
        let locked = self
            .selected_vehicle_details()
            .and_then(|details| details.locked);
        self.command_request(VehicleCommand::Lock(LockAction::from_locked(locked)))
    }

    pub fn window_toggle_request(&self) -> Option<CommandRequest> {
        if self.is_modal_open() {
            return None;
        }

        let windows_open = self
            .selected_vehicle_details()
            .and_then(|details| details.any_window_open());
        self.command_request(VehicleCommand::Window(WindowAction::from_windows_open(
            windows_open,
        )))
    }

    pub fn sentry_toggle_request(&self) -> Option<CommandRequest> {
        if self.is_modal_open() {
            return None;
        }

        let sentry_on = self
            .selected_vehicle_details()
            .and_then(|details| details.sentry_mode);
        self.command_request(VehicleCommand::Sentry(SentryAction::from_sentry_on(
            sentry_on,
        )))
    }

    pub fn charge_port_toggle_request(&self) -> Option<CommandRequest> {
        if self.is_modal_open() {
            return None;
        }

        let port_open = self
            .selected_vehicle_details()
            .and_then(|details| details.charge_port_door_open);
        self.command_request(VehicleCommand::ChargePort(
            ChargePortAction::from_port_open(port_open),
        ))
    }

    pub fn charge_toggle_request(&self) -> Option<CommandRequest> {
        if self.is_modal_open() {
            return None;
        }

        let charging_state = self
            .selected_vehicle_details()
            .and_then(|details| details.charging_state.as_deref());
        self.command_request(VehicleCommand::Charge(ChargeAction::from_charging_state(
            charging_state,
        )))
    }

    /// Mark `command` as running: show the spinner and its pending status.
    pub fn begin_command(&mut self, command: &VehicleCommand) {
        self.begin_async_command();
        self.status_message = command.pending_message();
    }

    pub fn apply_command_event(&mut self, event: CommandEvent) {
        match event {
            CommandEvent::Status { message } => self.status_message = message,
            CommandEvent::Finished(outcome) => self.apply_command_outcome(outcome),
        }
    }

    pub fn apply_command_outcome(&mut self, outcome: CommandOutcome) {
        self.end_async_command();
        let vin = outcome.vin.as_str();

        if let Some(percent) = outcome.charge_limit_left_at {
            if let Some(details) = self.vehicle_details_cache.get_mut(vin) {
                details.charge_limit_soc = Some(percent);
            }
            let _ = self.save_cached_vehicles();
        }

        match outcome.result {
            Ok(success) => {
                self.status_message = self.apply_command_success(vin, outcome.command, success);
                let _ = self.save_cached_vehicles();
            }
            Err(err) => {
                self.status_message = err.to_string();
            }
        }
    }

    /// Update the cached details for a command that succeeded; returns the status line.
    fn apply_command_success(
        &mut self,
        vin: &str,
        command: VehicleCommand,
        success: CommandSuccess,
    ) -> String {
        if let CommandSuccess::ChargeVerified {
            kind,
            is_charging,
            details,
        } = success
        {
            match details {
                Some(details) => {
                    self.vehicle_details_cache.insert(vin.to_string(), *details);
                }
                None if is_charging => {
                    if let Some(cached) = self.vehicle_details_cache.get_mut(vin) {
                        cached.charging_state =
                            Some(ChargeAction::Start.resulting_charging_state().into());
                    }
                }
                None => {}
            }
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

        let mut cached = self.vehicle_details_cache.get_mut(vin);
        match command {
            VehicleCommand::Climate(action) => {
                if let Some(details) = cached.as_mut() {
                    details.climate_on = Some(action.climate_on());
                }
                match action {
                    ClimateAction::Start => "Climate turned on".into(),
                    ClimateAction::Stop => "Climate turned off".into(),
                }
            }
            VehicleCommand::Lock(action) => {
                if let Some(details) = cached.as_mut() {
                    details.locked = Some(action.locked());
                }
                match action {
                    LockAction::Lock => "Vehicle locked".into(),
                    LockAction::Unlock => "Vehicle unlocked".into(),
                }
            }
            VehicleCommand::Window(action) => {
                if let Some(details) = cached.as_mut() {
                    details.set_windows_open_state(action.windows_open());
                }
                match action {
                    WindowAction::Vent => "Windows vented".into(),
                    WindowAction::Close => "Windows closed".into(),
                }
            }
            VehicleCommand::Sentry(action) => {
                if let Some(details) = cached.as_mut() {
                    details.sentry_mode = Some(action.sentry_on());
                }
                match action {
                    SentryAction::Enable => "Sentry Mode enabled".into(),
                    SentryAction::Disable => "Sentry Mode disabled".into(),
                }
            }
            VehicleCommand::Charge(action) => {
                if let Some(details) = cached.as_mut() {
                    details.charging_state = Some(action.resulting_charging_state().into());
                }
                match action {
                    ChargeAction::Start => "Charging started".into(),
                    ChargeAction::Stop => "Charging stopped".into(),
                }
            }
            VehicleCommand::SetClimateTemp {
                display_temp,
                temperature_unit,
                ..
            } => {
                if let Some(details) = cached.as_mut() {
                    details.driver_temp_setting = Some(display_temp);
                    details.passenger_temp_setting = Some(display_temp);
                }
                format!(
                    "Climate target set to {}°{}",
                    format_temp(display_temp),
                    temperature_unit
                )
            }
            VehicleCommand::SetChargeLimit { percent } => {
                if let Some(details) = cached.as_mut() {
                    details.charge_limit_soc = Some(percent);
                }
                format!("Charge limit set to {percent}%")
            }
            VehicleCommand::SetChargingAmps { amps } => {
                if let Some(details) = cached.as_mut() {
                    details.charging_amps = Some(amps);
                }
                format!("Charging current set to {amps} A")
            }
            VehicleCommand::Comfort(action) => {
                if let Some(details) = cached.as_mut() {
                    details.apply_comfort(action);
                }
                action.success_message()
            }
            VehicleCommand::ChargePort(action) => {
                if let Some(details) = cached.as_mut() {
                    details.charge_port_door_open = Some(action.port_open());
                }
                match action {
                    ChargePortAction::Open => "Charge port opened".into(),
                    ChargePortAction::Close => "Charge port closed".into(),
                }
            }
        }
    }

    pub fn is_editing_temp(&self) -> bool {
        self.temp_input.is_some()
    }

    pub fn is_editing_charge_limit(&self) -> bool {
        self.charge_limit_input.is_some()
    }

    pub fn is_editing_charging_amps(&self) -> bool {
        self.charging_amps_input.is_some()
    }

    pub fn is_help_open(&self) -> bool {
        self.help_selection.is_some()
    }

    pub fn is_modal_open(&self) -> bool {
        self.is_editing_temp()
            || self.is_editing_charge_limit()
            || self.is_editing_charging_amps()
            || self.is_comfort_open()
            || self.is_help_open()
    }

    pub fn open_help(&mut self) {
        if self.is_modal_open() {
            return;
        }
        self.help_selection = Some(0);
        self.status_message.clear();
    }

    pub fn close_help(&mut self) {
        self.help_selection = None;
        self.status_message = "Help closed".into();
    }

    pub fn help_move_selection(&mut self, delta: i32) {
        let Some(selected) = self.help_selection.as_mut() else {
            return;
        };
        let len = HELP_ENTRIES.len() as i32;
        if len == 0 {
            return;
        }
        let next = (*selected as i32 + delta).rem_euclid(len);
        *selected = next as usize;
    }

    pub fn help_entries(&self) -> &'static [HelpEntry] {
        HELP_ENTRIES
    }

    pub fn help_selected_index(&self) -> Option<usize> {
        self.help_selection
    }

    /// Closes help and returns the selected command to run.
    pub fn confirm_help_selection(&mut self) -> Option<HomeCommand> {
        let index = self.help_selection.take()?;
        HELP_ENTRIES.get(index).map(|entry| entry.command)
    }

    pub fn begin_temp_input(&mut self) {
        if self.is_modal_open() {
            return;
        }

        let Some(details) = self.selected_vehicle_details().cloned() else {
            self.status_message = "No vehicle details available. Press r to refresh.".into();
            return;
        };

        let gui_units = details.temperature_units.as_deref();
        let default_display = details
            .target_temp_setting()
            .unwrap_or_else(|| celsius_to_setting_display(22.0, gui_units));

        self.temp_input = Some(format_temp(default_display));
        // Modal shows the editor UI; keep status clear until validation fails or send starts.
        self.status_message.clear();
    }

    pub fn begin_charge_limit_input(&mut self) {
        if self.is_modal_open() {
            return;
        }

        let Some(details) = self.selected_vehicle_details().cloned() else {
            self.status_message = "No vehicle details available. Press r to refresh.".into();
            return;
        };

        let default = details.charge_limit_soc.unwrap_or(80);
        self.charge_limit_input = Some(default.to_string());
        self.status_message.clear();
    }

    pub fn is_comfort_open(&self) -> bool {
        self.comfort_selection.is_some()
    }

    /// Rows of the comfort screen for the selected vehicle.
    pub fn comfort_rows(&self) -> Vec<ComfortRow> {
        self.selected_vehicle_details()
            .map(comfort_menu::rows)
            .unwrap_or_default()
    }

    pub fn open_comfort(&mut self) {
        if self.is_modal_open() {
            return;
        }
        if self.selected_vehicle_details().is_none() {
            self.status_message = "No vehicle details available. Press r to refresh.".into();
            return;
        }
        self.comfort_selection = Some(0);
        self.status_message.clear();
    }

    pub fn close_comfort(&mut self) {
        self.comfort_selection = None;
    }

    pub fn move_comfort_selection(&mut self, delta: isize) {
        let count = self.comfort_rows().len() as isize;
        if let Some(selection) = self.comfort_selection.as_mut()
            && count > 0
        {
            *selection = (*selection as isize + delta).rem_euclid(count) as usize;
        }
    }

    /// Change the selected comfort row by `delta` options. Commands run one at a time, so
    /// nothing is sent while another is still running.
    pub fn comfort_step_request(&mut self, delta: i32, wrap: bool) -> Option<CommandRequest> {
        let row = *self.comfort_rows().get(self.comfort_selection?)?;
        if self.pending_commands > 0 {
            self.status_message = "Wait for the previous command to finish".into();
            return None;
        }
        let action = row.step(self.selected_vehicle_details()?, delta, wrap)?;
        let request = self.command_request(VehicleCommand::Comfort(action))?;
        self.begin_command(&request.command);
        Some(request)
    }

    pub fn begin_charging_amps_input(&mut self) {
        if self.is_modal_open() {
            return;
        }

        let Some(details) = self.selected_vehicle_details() else {
            self.status_message = "No vehicle details available. Press r to refresh.".into();
            return;
        };

        let default = details
            .charging_amps
            .unwrap_or(details.charging_amps_bounds().max);
        self.charging_amps_input = Some(default.to_string());
        self.status_message.clear();
    }

    pub fn cancel_charging_amps_input(&mut self) {
        self.charging_amps_input = None;
        self.status_message = "Charging amps edit cancelled".into();
    }

    pub fn append_charging_amps_input(&mut self, ch: char) {
        let Some(buffer) = self.charging_amps_input.as_mut() else {
            return;
        };

        if !ch.is_ascii_digit() || buffer.len() >= 2 {
            return;
        }
        buffer.push(ch);
        self.status_message.clear();
    }

    pub fn backspace_charging_amps_input(&mut self) {
        if let Some(buffer) = self.charging_amps_input.as_mut() {
            buffer.pop();
            self.status_message.clear();
        }
    }

    pub fn adjust_charging_amps_input(&mut self, delta: i16) {
        let Some(details) = self.selected_vehicle_details() else {
            return;
        };

        let bounds = details.charging_amps_bounds();
        let current = self
            .charging_amps_input
            .as_deref()
            .and_then(|value| value.parse::<i16>().ok())
            .or_else(|| details.charging_amps.map(i16::from))
            .unwrap_or(i16::from(bounds.max));
        let adjusted = clamp_charging_amps(current + delta, bounds);

        self.charging_amps_input = Some(adjusted.to_string());
        self.status_message.clear();
    }

    pub fn submit_charging_amps_input(&mut self) -> Option<CommandRequest> {
        let buffer = self.charging_amps_input.take()?;
        let details = self.selected_vehicle_details()?.clone();

        let amps = match parse_charging_amps(&buffer, details.charging_amps_bounds()) {
            Ok(value) => value,
            Err(err) => {
                self.charging_amps_input = Some(buffer);
                self.status_message = err;
                return None;
            }
        };

        if details.charging_amps == Some(amps) {
            self.status_message = format!("Charging current already {amps} A");
            return None;
        }

        let request = self.command_request(VehicleCommand::SetChargingAmps { amps })?;
        self.begin_command(&request.command);
        Some(request)
    }

    pub fn cancel_temp_input(&mut self) {
        self.temp_input = None;
        self.status_message = "Temperature edit cancelled".into();
    }

    pub fn append_temp_input(&mut self, ch: char) {
        let Some(buffer) = self.temp_input.as_mut() else {
            return;
        };

        if ch.is_ascii_digit() {
            if buffer.len() >= 5 {
                return;
            }
            buffer.push(ch);
            self.status_message.clear();
            return;
        }

        if ch == '.' && !buffer.contains('.') && buffer.len() < 5 {
            if buffer.is_empty() {
                buffer.push('0');
            }
            buffer.push('.');
            self.status_message.clear();
        }
    }

    pub fn backspace_temp_input(&mut self) {
        if let Some(buffer) = self.temp_input.as_mut() {
            buffer.pop();
            self.status_message.clear();
        }
    }

    pub fn adjust_temp_input(&mut self, delta: f64) {
        let Some(details) = self.selected_vehicle_details() else {
            return;
        };

        let gui_units = details.temperature_units.as_deref();
        let bounds = details.temp_bounds();
        let current = self
            .temp_input
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .or_else(|| details.target_temp_setting())
            .unwrap_or_else(|| celsius_to_setting_display(22.0, gui_units));
        let adjusted = clamp_setting_display(current + delta, bounds, gui_units);

        self.temp_input = Some(format_temp(adjusted));
        self.status_message.clear();
    }

    pub fn submit_temp_input(&mut self) -> Option<CommandRequest> {
        let buffer = self.temp_input.take()?;
        let vin = self.selected_vehicle()?.vin.clone();
        let details = self.selected_vehicle_details()?.clone();
        let access_token = self.tokens.as_ref()?.access_token.clone();
        let gui_units = details.temperature_units.as_deref();

        let bounds = details.temp_bounds();
        let celsius = match parse_display_temperature(&buffer, gui_units, bounds) {
            Ok(value) => round_celsius_for_api(value),
            Err(err) => {
                self.temp_input = Some(buffer);
                self.status_message = err;
                return None;
            }
        };

        let display_temp = celsius_to_setting_display(celsius, gui_units);
        let temperature_unit = details.display_temperature_unit().to_string();

        let command = VehicleCommand::SetClimateTemp {
            driver_celsius: celsius,
            passenger_celsius: celsius,
            display_temp,
            temperature_unit,
        };
        self.begin_command(&command);

        Some(CommandRequest {
            config: self.config.clone(),
            access_token,
            vin,
            command,
        })
    }

    pub fn cancel_charge_limit_input(&mut self) {
        self.charge_limit_input = None;
        self.status_message = "Charge limit edit cancelled".into();
    }

    pub fn append_charge_limit_input(&mut self, ch: char) {
        let Some(buffer) = self.charge_limit_input.as_mut() else {
            return;
        };

        if !ch.is_ascii_digit() || buffer.len() >= 3 {
            return;
        }
        buffer.push(ch);
        self.status_message.clear();
    }

    pub fn backspace_charge_limit_input(&mut self) {
        if let Some(buffer) = self.charge_limit_input.as_mut() {
            buffer.pop();
            self.status_message.clear();
        }
    }

    pub fn adjust_charge_limit_input(&mut self, delta: i16) {
        let Some(details) = self.selected_vehicle_details() else {
            return;
        };

        let bounds = details.charge_limit_bounds();
        let current = self
            .charge_limit_input
            .as_deref()
            .and_then(|value| value.parse::<i16>().ok())
            .or_else(|| details.charge_limit_soc.map(i16::from))
            .unwrap_or(80);
        let adjusted = clamp_charge_limit(current + delta, bounds);

        self.charge_limit_input = Some(adjusted.to_string());
        self.status_message.clear();
    }

    pub fn submit_charge_limit_input(&mut self) -> Option<CommandRequest> {
        let buffer = self.charge_limit_input.take()?;
        let vin = self.selected_vehicle()?.vin.clone();
        let details = self.selected_vehicle_details()?.clone();
        let access_token = self.tokens.as_ref()?.access_token.clone();

        let bounds = details.charge_limit_bounds();
        let percent = match parse_charge_limit(&buffer, bounds) {
            Ok(value) => value,
            Err(err) => {
                self.charge_limit_input = Some(buffer);
                self.status_message = err;
                return None;
            }
        };

        if details.charge_limit_soc == Some(percent) {
            self.status_message = format!("Charge limit already {percent}%");
            return None;
        }

        let command = VehicleCommand::SetChargeLimit { percent };
        self.begin_command(&command);

        Some(CommandRequest {
            config: self.config.clone(),
            access_token,
            vin,
            command,
        })
    }

    pub fn select_previous_vehicle(&mut self) {
        if self.vehicles.is_empty() {
            return;
        }
        self.selected_vehicle = self.selected_vehicle.saturating_sub(1);
        let _ = self.save_cached_vehicles();
    }

    pub fn select_next_vehicle(&mut self) {
        if self.vehicles.is_empty() {
            return;
        }
        let last = self.vehicles.len().saturating_sub(1);
        self.selected_vehicle = (self.selected_vehicle + 1).min(last);
        let _ = self.save_cached_vehicles();
    }

    pub fn logout(&mut self) -> Result<()> {
        self.token_store.clear()?;
        self.vehicle_store.clear()?;
        self.tokens = None;
        self.pending_state = None;
        self.clear_vehicle_data();
        self.screen = Screen::Auth;
        self.auth_status = AuthStatus::NotAuthenticated;
        self.status_message = "Signed out. Press Enter to sign in again.".into();
        Ok(())
    }

    pub fn set_error(&mut self, error: AppError) {
        self.pending_state = None;
        self.auth_status = AuthStatus::Error(error.to_string());
        self.status_message = error.to_string();
        self.screen = Screen::Auth;
    }

    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        self.tokens.as_ref().map(|tokens| tokens.expires_at)
    }

    pub fn login_timeout(&self) -> std::time::Duration {
        LOGIN_TIMEOUT
    }
}

#[derive(Debug, Clone)]
pub struct VehicleLoadRequest {
    pub config: Config,
    pub access_token: String,
}

pub async fn refresh_vehicles(request: VehicleLoadRequest) -> Result<VehicleRefreshResult> {
    let api = FleetApi::from_config(&request.config)?;
    api.refresh_vehicles(&request.config, &request.access_token)
        .await
}

#[cfg(test)]
mod tests {
    use crate::api::Vehicle;
    use crate::auth::oauth::OAuthClient;
    use crate::auth::store::{StoredTokens, TokenStore};
    use crate::config::Config;
    use crate::error::AppError;
    use crate::store::VehicleStore;

    use super::*;

    fn test_config() -> Config {
        Config {
            client_id: "test-client".into(),
            client_secret: "test-secret".into(),
            redirect_uri: "http://localhost:8484/callback".into(),
            audience: "https://fleet-api.prd.na.vn.cloud.tesla.com".into(),
            callback_port: 8484,
            domain: Some("example.com".into()),
            command_proxy_url: None,
            command_proxy_ca_cert: None,
            fleet_key_path: None,
        }
    }

    fn test_app() -> App {
        App {
            screen: Screen::Home,
            auth_status: AuthStatus::Authenticated,
            tokens: Some(StoredTokens {
                access_token: "test-token".into(),
                refresh_token: "test-refresh".into(),
                expires_at: Utc::now() + chrono::Duration::hours(1),
            }),
            status_message: String::new(),
            vehicles: vec![
                Vehicle {
                    id: "1".into(),
                    vin: "5YJSA11111111111".into(),
                    display_name: "Car 1".into(),
                    state: "online".into(),
                    in_service: false,
                },
                Vehicle {
                    id: "2".into(),
                    vin: "5YJSA22222222222".into(),
                    display_name: "Car 2".into(),
                    state: "asleep".into(),
                    in_service: false,
                },
            ],
            vehicles_status: VehiclesStatus::Loaded,
            vehicle_details_cache: HashMap::new(),
            details_refreshed_at: None,
            selected_vehicle: 0,
            refresh_spinner_frame: 0,
            temp_input: None,
            charge_limit_input: None,
            charging_amps_input: None,
            comfort_selection: None,
            help_selection: None,
            pending_commands: 0,
            config: test_config(),
            oauth: OAuthClient::new(test_config()),
            token_store: TokenStore::with_path(std::env::temp_dir().join("lazytesla-app-test.json")),
            vehicle_store: VehicleStore::with_path(
                std::env::temp_dir().join(format!("lazytesla-vehicles-app-test-{}", std::process::id())),
            ),
            pending_state: None,
        }
    }

    #[test]
    fn sentry_toggle_enables_then_disables_from_cached_state() {
        let mut app = test_app();
        let vin = "5YJSA11111111111";
        let mut details: VehicleDetails = serde_json::from_value(serde_json::json!({
            "vin": vin, "display_name": "Car 1", "state": "online", "in_service": false,
            "battery_level": null, "charging_state": null, "battery_range": null,
            "charge_limit_soc": null, "locked": null, "odometer": null, "car_version": null,
            "inside_temp": null, "outside_temp": null, "climate_on": null,
            "driver_temp_setting": null, "passenger_temp_setting": null,
            "min_avail_temp_celsius": null, "max_avail_temp_celsius": null,
            "temperature_units": null, "fetched_at": "2026-12-21T00:00:00Z",
        }))
        .expect("details");
        details.sentry_mode = Some(false);
        app.vehicle_details_cache.insert(vin.into(), details);

        let request = app.sentry_toggle_request().expect("request");
        assert_eq!(request.command, VehicleCommand::Sentry(SentryAction::Enable));

        app.begin_command(&request.command);
        app.apply_command_outcome(CommandOutcome::new(
            vin,
            request.command,
            Ok(CommandSuccess::Done),
        ));
        assert_eq!(
            app.vehicle_details_cache.get(vin).unwrap().sentry_mode,
            Some(true)
        );
        assert_eq!(app.status_message, "Sentry Mode enabled");

        let request = app.sentry_toggle_request().expect("request");
        assert_eq!(request.command, VehicleCommand::Sentry(SentryAction::Disable));
    }

    #[test]
    fn apply_vehicle_refresh_updates_cache() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        let details = VehicleDetails {
            vin: "5YJSA99999999999".into(),
            display_name: "Roadster".into(),
            state: "offline".into(),
            in_service: true,
            battery_level: Some(80),
            charging_state: Some("Complete".into()),
            battery_range: Some(250.0),
            charge_rate: None,
            charge_limit_soc: Some(90),
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
            locked: Some(true),
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
            odometer: Some(12_345.0),
            car_version: Some("2024.1".into()),
            inside_temp: Some(21.0),
            outside_temp: Some(10.0),
            climate_on: Some(false),
            driver_temp_setting: None,
            passenger_temp_setting: None,
            min_avail_temp_celsius: None,
            max_avail_temp_celsius: None,
            temperature_units: Some("F".into()),
            cached: false,
            fetched_at,
        };

        let mut cache = HashMap::new();
        cache.insert(details.vin.clone(), details);

        app.apply_vehicle_refresh(Ok(VehicleRefreshResult {
            vehicles: vec![Vehicle {
                id: "9".into(),
                vin: "5YJSA99999999999".into(),
                display_name: "Roadster".into(),
                state: "offline".into(),
                in_service: true,
            }],
            details: cache,
        }));

        assert_eq!(app.vehicles.len(), 1);
        assert_eq!(app.vehicles_status, VehiclesStatus::Loaded);
        assert!(app.selected_vehicle_details().is_some());
        assert_eq!(app.selected_vehicle_details().unwrap().battery_level, Some(80));
    }

    #[test]
    fn apply_vehicle_refresh_records_errors() {
        let mut app = test_app();
        app.apply_vehicle_refresh(Err(AppError::Api("registration required".into())));

        assert_eq!(app.vehicles.len(), 2);
        assert_eq!(app.vehicles_status, VehiclesStatus::Loaded);
        assert!(app.status_message.contains("Refresh failed"));
    }

    #[test]
    fn apply_vehicle_refresh_error_without_cache_sets_error_state() {
        let mut app = test_app();
        app.vehicles.clear();
        app.apply_vehicle_refresh(Err(AppError::Api("registration required".into())));

        assert!(app.vehicles.is_empty());
        assert_eq!(
            app.vehicles_status,
            VehiclesStatus::Error("API error: registration required".into())
        );
    }

    #[test]
    fn begin_vehicle_refresh_keeps_loaded_vehicles_visible() {
        let mut app = test_app();
        app.begin_vehicle_refresh();

        assert_eq!(app.vehicles.len(), 2);
        assert_eq!(app.vehicles_status, VehiclesStatus::Loading);
        assert!(app.shows_spinner());
    }

    #[test]
    fn begin_climate_command_shows_spinner() {
        let mut app = test_app();
        app.begin_command(&VehicleCommand::Climate(ClimateAction::Start));

        assert!(app.shows_spinner());
        assert_eq!(app.status_message, "Turning climate on...");
    }

    #[test]
    fn apply_climate_command_hides_spinner() {
        let mut app = test_app();
        app.begin_command(&VehicleCommand::Climate(ClimateAction::Start));
        app.apply_command_outcome(CommandOutcome::new(
            "5YJSA11111111111",
            VehicleCommand::Climate(ClimateAction::Start),
            Ok(CommandSuccess::Done),
        ));

        assert!(!app.shows_spinner());
    }

    #[test]
    fn begin_lock_command_shows_spinner() {
        let mut app = test_app();
        app.begin_command(&VehicleCommand::Lock(LockAction::Lock));

        assert!(app.shows_spinner());
        assert_eq!(app.status_message, "Locking vehicle...");
    }

    #[test]
    fn climate_toggle_request_starts_when_climate_off() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(false),
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        let request = app.climate_toggle_request().expect("request should exist");

        assert_eq!(request.command, VehicleCommand::Climate(ClimateAction::Start));
        assert_eq!(request.vin, "5YJSA11111111111");
    }

    #[test]
    fn climate_toggle_request_stops_when_climate_on() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(true),
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        let request = app.climate_toggle_request().expect("request should exist");

        assert_eq!(request.command, VehicleCommand::Climate(ClimateAction::Stop));
    }

    #[test]
    fn lock_toggle_request_locks_when_unlocked() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: Some(false),
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        let request = app.lock_toggle_request().expect("request should exist");

        assert_eq!(request.command, VehicleCommand::Lock(LockAction::Lock));
        assert_eq!(request.vin, "5YJSA11111111111");
    }

    #[test]
    fn lock_toggle_request_unlocks_when_locked() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: Some(true),
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        let request = app.lock_toggle_request().expect("request should exist");

        assert_eq!(request.command, VehicleCommand::Lock(LockAction::Unlock));
    }

    #[test]
    fn apply_lock_command_updates_cached_state() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: Some(false),
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        app.apply_command_outcome(CommandOutcome::new(
            "5YJSA11111111111",
            VehicleCommand::Lock(LockAction::Lock),
            Ok(CommandSuccess::Done),
        ));

        assert_eq!(
            app.vehicle_details_cache
                .get("5YJSA11111111111")
                .unwrap()
                .locked,
            Some(true)
        );
        assert_eq!(app.status_message, "Vehicle locked");
    }

    #[test]
    fn window_toggle_request_vents_when_closed() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
                charge_limit_soc_min: None,
                charge_limit_soc_max: None,
                locked: None,
                fd_window: Some(0),
                fp_window: Some(0),
                rd_window: Some(0),
                rp_window: Some(0),
                sentry_mode: None,
                charging_amps: None,
                charging_amps_max: None,
                charger_actual_current: None,
                charger_voltage: None,
                charger_power: None,
                minutes_to_full_charge: None,
                charge_port_door_open: None,
                seat_heater_left: None,
                seat_heater_right: None,
                seat_heater_rear_left: None,
                seat_heater_rear_center: None,
                seat_heater_rear_right: None,
                steering_wheel_heater: None,
                defrost_mode: None,
                climate_keeper_mode: None,
                cabin_overheat_protection: None,
                supports_fan_only_cabin_overheat_protection: None,
                user_present: None,
                driver_front_door_open: None,
                driver_rear_door_open: None,
                passenger_front_door_open: None,
                passenger_rear_door_open: None,
                frunk_open: None,
                trunk_open: None,
                tire_pressure_fl: None,
                tire_pressure_fr: None,
                tire_pressure_rl: None,
                tire_pressure_rr: None,
                tire_pressure_warning: None,
                tire_pressure_units: None,
                software_update_status: None,
                software_update_version: None,
                software_update_download_percent: None,
                software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        let request = app.window_toggle_request().expect("request");
        assert_eq!(request.command, VehicleCommand::Window(WindowAction::Vent));
    }

    #[test]
    fn apply_window_command_updates_cached_state() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
                charge_limit_soc_min: None,
                charge_limit_soc_max: None,
                locked: None,
                fd_window: Some(0),
                fp_window: Some(0),
                rd_window: Some(0),
                rp_window: Some(0),
                sentry_mode: None,
                charging_amps: None,
                charging_amps_max: None,
                charger_actual_current: None,
                charger_voltage: None,
                charger_power: None,
                minutes_to_full_charge: None,
                charge_port_door_open: None,
                seat_heater_left: None,
                seat_heater_right: None,
                seat_heater_rear_left: None,
                seat_heater_rear_center: None,
                seat_heater_rear_right: None,
                steering_wheel_heater: None,
                defrost_mode: None,
                climate_keeper_mode: None,
                cabin_overheat_protection: None,
                supports_fan_only_cabin_overheat_protection: None,
                user_present: None,
                driver_front_door_open: None,
                driver_rear_door_open: None,
                passenger_front_door_open: None,
                passenger_rear_door_open: None,
                frunk_open: None,
                trunk_open: None,
                tire_pressure_fl: None,
                tire_pressure_fr: None,
                tire_pressure_rl: None,
                tire_pressure_rr: None,
                tire_pressure_warning: None,
                tire_pressure_units: None,
                software_update_status: None,
                software_update_version: None,
                software_update_download_percent: None,
                software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        app.apply_command_outcome(CommandOutcome::new(
            "5YJSA11111111111",
            VehicleCommand::Window(WindowAction::Vent),
            Ok(CommandSuccess::Done),
        ));

        let details = app.vehicle_details_cache.get("5YJSA11111111111").unwrap();
        assert_eq!(details.any_window_open(), Some(true));
        assert_eq!(app.status_message, "Windows vented");
    }

    #[test]
    fn charge_toggle_request_stops_when_charging() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: Some(40),
                charging_state: Some("Charging".into()),
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: Some(80),
                charge_limit_soc_min: None,
                charge_limit_soc_max: None,
                locked: None,
                fd_window: None,
                fp_window: None,
                rd_window: None,
                rp_window: None,
                sentry_mode: None,
                charging_amps: None,
                charging_amps_max: None,
                charger_actual_current: None,
                charger_voltage: None,
                charger_power: None,
                minutes_to_full_charge: None,
                charge_port_door_open: None,
                seat_heater_left: None,
                seat_heater_right: None,
                seat_heater_rear_left: None,
                seat_heater_rear_center: None,
                seat_heater_rear_right: None,
                steering_wheel_heater: None,
                defrost_mode: None,
                climate_keeper_mode: None,
                cabin_overheat_protection: None,
                supports_fan_only_cabin_overheat_protection: None,
                user_present: None,
                driver_front_door_open: None,
                driver_rear_door_open: None,
                passenger_front_door_open: None,
                passenger_rear_door_open: None,
                frunk_open: None,
                trunk_open: None,
                tire_pressure_fl: None,
                tire_pressure_fr: None,
                tire_pressure_rl: None,
                tire_pressure_rr: None,
                tire_pressure_warning: None,
                tire_pressure_units: None,
                software_update_status: None,
                software_update_version: None,
                software_update_download_percent: None,
                software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        let request = app.charge_toggle_request().expect("request");
        assert_eq!(request.command, VehicleCommand::Charge(ChargeAction::Stop));
    }

    #[test]
    fn failed_limit_restore_updates_cached_limit_and_reports_it() {
        let mut app = test_app();
        let vin = "5YJSA11111111111";
        let mut details: VehicleDetails = serde_json::from_value(serde_json::json!({
            "vin": vin,
            "display_name": "Car 1",
            "state": "online",
            "in_service": false,
            "fetched_at": Utc::now(),
        }))
        .expect("details");
        details.charge_limit_soc = Some(80);
        app.vehicle_details_cache.insert(vin.into(), details);

        app.apply_command_outcome(CommandOutcome {
            vin: vin.into(),
            command: VehicleCommand::Charge(ChargeAction::Start),
            result: Err(AppError::Api("charge limit was left at 81%".into())),
            charge_limit_left_at: Some(81),
        });

        assert_eq!(
            app.vehicle_details_cache.get(vin).unwrap().charge_limit_soc,
            Some(81)
        );
        assert!(app.status_message.contains("left at 81%"));
    }

    #[test]
    fn help_confirm_returns_selected_command() {
        let mut app = test_app();
        app.open_help();
        assert!(app.is_help_open());
        app.help_move_selection(2); // refresh
        let command = app.confirm_help_selection().expect("command");
        assert_eq!(command, HomeCommand::Refresh);
        assert!(!app.is_help_open());
    }

    #[test]
    fn begin_temp_input_seeds_from_target_setting() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(true),
                driver_temp_setting: Some(72.0),
                passenger_temp_setting: Some(72.0),
                min_avail_temp_celsius: Some(15.0),
                max_avail_temp_celsius: Some(28.0),
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );

        app.begin_temp_input();

        assert_eq!(app.temp_input.as_deref(), Some("72"));
        assert!(app.is_editing_temp());
        assert!(app.status_message.is_empty());
    }

    #[test]
    fn submit_temp_input_converts_fahrenheit_to_celsius_for_api() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(true),
                driver_temp_setting: Some(72.0),
                passenger_temp_setting: None,
                min_avail_temp_celsius: Some(15.0),
                max_avail_temp_celsius: Some(28.0),
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );
        app.temp_input = Some("72".into());

        let request = app.submit_temp_input().expect("request");

        assert_eq!(
            request.command,
            VehicleCommand::SetClimateTemp {
                driver_celsius: 22.0,
                passenger_celsius: 22.0,
                display_temp: 72.0,
                temperature_unit: "F".into(),
            }
        );
        assert!(app.shows_spinner());
    }

    #[test]
    fn submit_temp_input_rejects_below_vehicle_minimum() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(true),
                driver_temp_setting: Some(72.0),
                passenger_temp_setting: None,
                min_avail_temp_celsius: Some(15.0),
                max_avail_temp_celsius: Some(28.0),
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );
        app.temp_input = Some("58".into());

        assert!(app.submit_temp_input().is_none());
        assert_eq!(app.temp_input.as_deref(), Some("58"));
        assert!(app.status_message.contains("59°F"));
    }

    #[test]
    fn adjust_temp_input_clamps_to_vehicle_bounds() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(true),
                driver_temp_setting: Some(82.0),
                passenger_temp_setting: None,
                min_avail_temp_celsius: Some(15.0),
                max_avail_temp_celsius: Some(28.0),
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );
        app.temp_input = Some("82".into());

        app.adjust_temp_input(1.0);

        assert_eq!(app.temp_input.as_deref(), Some("82"));
    }

    #[test]
    fn begin_charge_limit_input_seeds_from_cached_limit() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: Some(55),
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: Some(90),
                charge_limit_soc_min: Some(50),
                charge_limit_soc_max: Some(100),
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );

        app.begin_charge_limit_input();

        assert_eq!(app.charge_limit_input.as_deref(), Some("90"));
        assert!(app.is_editing_charge_limit());
    }

    #[test]
    fn submit_charge_limit_rejects_below_minimum() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: Some(80),
                charge_limit_soc_min: Some(50),
                charge_limit_soc_max: Some(100),
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );
        app.charge_limit_input = Some("40".into());

        assert!(app.submit_charge_limit_input().is_none());
        assert_eq!(app.charge_limit_input.as_deref(), Some("40"));
        assert!(app.status_message.contains("50%"));
    }

    #[test]
    fn submit_charge_limit_skips_when_unchanged() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: Some(90),
                charge_limit_soc_min: Some(50),
                charge_limit_soc_max: Some(100),
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );
        app.charge_limit_input = Some("90".into());

        assert!(app.submit_charge_limit_input().is_none());
        assert!(app.charge_limit_input.is_none());
        assert!(!app.is_editing_charge_limit());
        assert_eq!(app.status_message, "Charge limit already 90%");
        assert!(!app.shows_spinner());
    }

    #[test]
    fn adjust_charge_limit_clamps_to_bounds() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: Some(100),
                charge_limit_soc_min: Some(50),
                charge_limit_soc_max: Some(100),
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );
        app.charge_limit_input = Some("100".into());

        app.adjust_charge_limit_input(1);

        assert_eq!(app.charge_limit_input.as_deref(), Some("100"));
    }

    #[test]
    fn apply_set_charge_limit_updates_cached_limit() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: Some(80),
                charge_limit_soc_min: Some(50),
                charge_limit_soc_max: Some(100),
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );

        app.apply_command_outcome(CommandOutcome::new(
            "5YJSA11111111111",
            VehicleCommand::SetChargeLimit { percent: 70 },
            Ok(CommandSuccess::Done),
        ));

        assert_eq!(
            app.vehicle_details_cache["5YJSA11111111111"].charge_limit_soc,
            Some(70)
        );
        assert_eq!(app.status_message, "Charge limit set to 70%");
    }

    fn app_with_charging_details(amps: Option<u8>, amps_max: Option<u8>) -> App {
        let mut app = test_app();
        let mut details: VehicleDetails = serde_json::from_value(serde_json::json!({
            "vin": "5YJSA11111111111", "display_name": "Car 1", "state": "online",
            "in_service": false, "battery_level": null, "charging_state": null,
            "battery_range": null, "charge_limit_soc": null, "locked": null,
            "odometer": null, "car_version": null, "inside_temp": null, "outside_temp": null,
            "climate_on": null, "driver_temp_setting": null, "passenger_temp_setting": null,
            "min_avail_temp_celsius": null, "max_avail_temp_celsius": null,
            "temperature_units": null, "fetched_at": "2026-12-22T00:00:00Z"
        }))
        .expect("details");
        details.charging_amps = amps;
        details.charging_amps_max = amps_max;
        app.vehicle_details_cache
            .insert("5YJSA11111111111".into(), details);
        app
    }

    #[test]
    fn comfort_screen_sends_one_change_at_a_time_and_records_the_result() {
        use crate::api::{ComfortAction, Seat};

        let mut app = app_with_charging_details(None, None);
        let vin = "5YJSA11111111111";
        {
            let details = app.vehicle_details_cache.get_mut(vin).unwrap();
            details.seat_heater_left = Some(0);
            details.seat_heater_right = Some(0);
        }

        app.open_comfort();
        assert!(app.is_comfort_open());
        app.move_comfort_selection(1);

        let request = app.comfort_step_request(1, false).expect("request");
        let expected = ComfortAction::SeatHeat { seat: Seat::FrontRight, level: 1 };
        assert_eq!(request.command, VehicleCommand::Comfort(expected));

        // The first command is still running.
        assert!(app.comfort_step_request(1, false).is_none());
        assert_eq!(app.status_message, "Wait for the previous command to finish");

        app.apply_command_outcome(CommandOutcome::new(
            vin,
            request.command,
            Ok(CommandSuccess::Done),
        ));
        assert_eq!(app.vehicle_details_cache[vin].seat_heater_right, Some(1));
        assert_eq!(app.status_message, "Front right seat heat set to 1");

        // Off is the first option: stepping down from it changes nothing.
        app.move_comfort_selection(-1);
        assert!(app.comfort_step_request(-1, false).is_none());
    }

    #[test]
    fn charging_amps_input_is_seeded_and_clamped_to_what_the_car_allows() {
        let mut app = app_with_charging_details(Some(32), Some(32));

        app.begin_charging_amps_input();
        assert_eq!(app.charging_amps_input.as_deref(), Some("32"));

        app.adjust_charging_amps_input(1);
        assert_eq!(app.charging_amps_input.as_deref(), Some("32"));
        app.adjust_charging_amps_input(-2);
        assert_eq!(app.charging_amps_input.as_deref(), Some("30"));
    }

    #[test]
    fn submit_charging_amps_rejects_out_of_range_and_skips_unchanged() {
        let mut app = app_with_charging_details(Some(32), Some(32));

        app.charging_amps_input = Some("40".into());
        assert!(app.submit_charging_amps_input().is_none());
        assert_eq!(app.charging_amps_input.as_deref(), Some("40"));
        assert!(app.status_message.contains("between 5 A and 32 A"));

        app.charging_amps_input = Some("32".into());
        assert!(app.submit_charging_amps_input().is_none());
        assert!(!app.is_editing_charging_amps());
        assert_eq!(app.status_message, "Charging current already 32 A");
    }

    #[test]
    fn charging_amps_and_port_results_update_cached_details() {
        let mut app = app_with_charging_details(Some(32), Some(32));
        let vin = "5YJSA11111111111";

        app.apply_command_outcome(CommandOutcome::new(
            vin,
            VehicleCommand::SetChargingAmps { amps: 16 },
            Ok(CommandSuccess::Done),
        ));
        assert_eq!(app.vehicle_details_cache[vin].charging_amps, Some(16));
        assert_eq!(app.status_message, "Charging current set to 16 A");

        app.apply_command_outcome(CommandOutcome::new(
            vin,
            VehicleCommand::ChargePort(ChargePortAction::Open),
            Ok(CommandSuccess::Done),
        ));
        assert_eq!(
            app.vehicle_details_cache[vin].charge_port_door_open,
            Some(true)
        );
        assert_eq!(app.status_message, "Charge port opened");
    }

    #[test]
    fn apply_set_climate_temp_updates_cached_target() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
                charge_limit_soc_min: None,
                charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(true),
                driver_temp_setting: Some(70.0),
                passenger_temp_setting: Some(70.0),
                min_avail_temp_celsius: Some(15.0),
                max_avail_temp_celsius: Some(28.0),
                temperature_units: Some("F".into()),
                cached: false,
                fetched_at,
            },
        );

        app.apply_command_outcome(CommandOutcome::new(
            "5YJSA11111111111",
            VehicleCommand::SetClimateTemp {
                driver_celsius: 22.0,
                passenger_celsius: 22.0,
                display_temp: 72.0,
                temperature_unit: "F".into(),
            },
            Ok(CommandSuccess::Done),
        ));

        let details = app
            .vehicle_details_cache
            .get("5YJSA11111111111")
            .expect("details");
        assert_eq!(details.driver_temp_setting, Some(72.0));
        assert_eq!(details.passenger_temp_setting, Some(72.0));
        assert_eq!(app.status_message, "Climate target set to 72°F");
    }

    #[test]
    fn apply_climate_command_updates_cached_state() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: None,
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: Some(false),
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        app.apply_command_outcome(CommandOutcome::new(
            "5YJSA11111111111",
            VehicleCommand::Climate(ClimateAction::Start),
            Ok(CommandSuccess::Done),
        ));

        assert_eq!(
            app.vehicle_details_cache
                .get("5YJSA11111111111")
                .unwrap()
                .climate_on,
            Some(true)
        );
        assert_eq!(app.status_message, "Climate turned on");
    }

    #[test]
    fn apply_vehicle_refresh_preserves_selected_vehicle_by_vin() {
        let mut app = test_app();
        app.selected_vehicle = 1;

        app.apply_vehicle_refresh(Ok(VehicleRefreshResult {
            vehicles: vec![
                Vehicle {
                    id: "1".into(),
                    vin: "5YJSA11111111111".into(),
                    display_name: "Car 1".into(),
                    state: "online".into(),
                    in_service: false,
                },
                Vehicle {
                    id: "2".into(),
                    vin: "5YJSA22222222222".into(),
                    display_name: "Car 2".into(),
                    state: "asleep".into(),
                    in_service: false,
                },
            ],
            details: HashMap::new(),
        }));

        assert_eq!(app.selected_vehicle, 1);
        assert_eq!(app.vehicles[1].vin, "5YJSA22222222222");
    }

    #[test]
    fn vehicle_selection_does_not_clear_cache() {
        let mut app = test_app();
        let fetched_at = Utc::now();
        app.vehicle_details_cache.insert(
            "5YJSA11111111111".into(),
            VehicleDetails {
                vin: "5YJSA11111111111".into(),
                display_name: "Car 1".into(),
                state: "online".into(),
                in_service: false,
                battery_level: Some(50),
                charging_state: None,
                battery_range: None,
            charge_rate: None,
                charge_limit_soc: None,
            charge_limit_soc_min: None,
            charge_limit_soc_max: None,
                locked: None,
            fd_window: None,
            fp_window: None,
            rd_window: None,
            rp_window: None,
            sentry_mode: None,
            charging_amps: None,
            charging_amps_max: None,
            charger_actual_current: None,
            charger_voltage: None,
            charger_power: None,
            minutes_to_full_charge: None,
            charge_port_door_open: None,
            seat_heater_left: None,
            seat_heater_right: None,
            seat_heater_rear_left: None,
            seat_heater_rear_center: None,
            seat_heater_rear_right: None,
            steering_wheel_heater: None,
            defrost_mode: None,
            climate_keeper_mode: None,
            cabin_overheat_protection: None,
            supports_fan_only_cabin_overheat_protection: None,
            user_present: None,
            driver_front_door_open: None,
            driver_rear_door_open: None,
            passenger_front_door_open: None,
            passenger_rear_door_open: None,
            frunk_open: None,
            trunk_open: None,
            tire_pressure_fl: None,
            tire_pressure_fr: None,
            tire_pressure_rl: None,
            tire_pressure_rr: None,
            tire_pressure_warning: None,
            tire_pressure_units: None,
            software_update_status: None,
            software_update_version: None,
            software_update_download_percent: None,
            software_update_install_percent: None,
                odometer: None,
                car_version: None,
                inside_temp: None,
                outside_temp: None,
                climate_on: None,
                driver_temp_setting: None,
                passenger_temp_setting: None,
                min_avail_temp_celsius: None,
                max_avail_temp_celsius: None,
                temperature_units: None,
                cached: false,
                fetched_at,
            },
        );

        app.select_next_vehicle();
        assert_eq!(app.selected_vehicle, 1);
        assert_eq!(app.vehicle_details_cache.len(), 1);
    }
}