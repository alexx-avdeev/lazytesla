use std::time::{Duration, Instant};

use lazytesla::api::VehicleRefreshResult;
use lazytesla::app::{refresh_vehicles, App, Screen};
use lazytesla::auth::oauth::{OAuthClient, TokenSet};
use lazytesla::auth::server::CallbackServer;
use lazytesla::cli::{self, CliError, Invocation};
use lazytesla::command::{run_command, CommandEvent, CommandRequest};
use lazytesla::config::Config;
use lazytesla::error::{AppError, Result};
use lazytesla::help_menu::HomeCommand;
use lazytesla::tui;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::sync::mpsc;

struct CommandChannels {
    refresh_tx: mpsc::UnboundedSender<Result<VehicleRefreshResult>>,
    /// Progress and results of every vehicle command.
    command_tx: mpsc::UnboundedSender<CommandEvent>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let invocation = match cli::parse_args(std::env::args().skip(1)) {
        Ok(invocation) => invocation,
        Err(message) => {
            eprintln!("{message}");
            eprintln!();
            eprint!("{}", cli::USAGE);
            std::process::exit(2);
        }
    };
    match invocation {
        Invocation::Help => {
            print!("{}", cli::USAGE);
            return Ok(());
        }
        Invocation::Version => {
            println!("lazytesla {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }

    // Shell variables win, then .env in the current directory, then the config directory.
    Config::load_env_files();

    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) if invocation != Invocation::Tui => {
            println!("{}", CliError::from(err).to_json());
            std::process::exit(1);
        }
        Err(err) => {
            eprintln!("{err}");
            eprintln!();
            eprintln!("Set TESLA_CLIENT_ID and TESLA_CLIENT_SECRET before running.");
            std::process::exit(1);
        }
    };

    let ok = match invocation {
        Invocation::Status => print_result(cli::status(&config).await),
        Invocation::Wake { vin } => print_result(cli::wake(&config, &vin).await),
        Invocation::Run { vin, command } => {
            cli::run(&config, &vin, command, &mut |line| println!("{line}")).await
        }
        Invocation::Tui | Invocation::Help | Invocation::Version => {
            return run_tui(config).await;
        }
    };
    std::process::exit(if ok { 0 } else { 1 });
}

fn print_result(result: std::result::Result<serde_json::Value, CliError>) -> bool {
    match result {
        Ok(value) => {
            println!("{value}");
            true
        }
        Err(err) => {
            println!("{}", err.to_json());
            false
        }
    }
}

/// A car takes up to a minute to act on a command (a new charging current ramps in from
/// 0 A), so the details are read again this long after a command succeeds.
const SETTLE_REFRESH_DELAYS: [Duration; 2] = [Duration::from_secs(20), Duration::from_secs(60)];

async fn run_tui(config: Config) -> Result<()> {

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, config).await;
    ratatui::restore();
    result
}

async fn run(terminal: &mut ratatui::DefaultTerminal, config: Config) -> Result<()> {
    let mut app = App::new(config).await?;
    let (auth_tx, mut auth_rx) = mpsc::unbounded_channel::<Result<TokenSet>>();
    let (refresh_tx, mut refresh_rx) =
        mpsc::unbounded_channel::<Result<VehicleRefreshResult>>();
    let (command_tx, mut command_rx) = mpsc::unbounded_channel::<CommandEvent>();

    let channels = CommandChannels {
        refresh_tx: refresh_tx.clone(),
        command_tx: command_tx.clone(),
    };

    if app.is_authenticated() {
        request_vehicle_refresh(&mut app, channels.refresh_tx.clone());
    }

    // Follow-up refreshes owed after the last successful command, soonest first.
    let mut settle_refreshes: Vec<Instant> = Vec::new();

    loop {
        app.tick_spinner();
        terminal.draw(|frame| tui::draw(frame, &app))?;

        if let Ok(result) = auth_rx.try_recv() {
            match result {
                Ok(tokens) => {
                    if let Err(err) = app.set_authenticated(tokens).await {
                        app.set_error(err);
                    } else {
                        request_vehicle_refresh(&mut app, channels.refresh_tx.clone());
                    }
                }
                Err(err) => app.set_error(err),
            }
        }

        if let Ok(result) = refresh_rx.try_recv() {
            app.apply_vehicle_refresh(result);
        }

        while let Ok(event) = command_rx.try_recv() {
            if matches!(&event, CommandEvent::Finished(outcome) if outcome.result.is_ok()) {
                let now = Instant::now();
                settle_refreshes = SETTLE_REFRESH_DELAYS.iter().map(|delay| now + *delay).collect();
            }
            app.apply_command_event(event);
        }

        if settle_refreshes.first().is_some_and(|due| *due <= Instant::now())
            && !app.shows_spinner()
            && !app.is_modal_open()
        {
            settle_refreshes.remove(0);
            request_vehicle_refresh(&mut app, channels.refresh_tx.clone());
        }

        if event::poll(Duration::from_millis(100))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }

                if app.screen == Screen::Home && app.is_editing_temp() {
                    if handle_temp_input_key(&mut app, key.code, &channels.command_tx) {
                        continue;
                    }
                }

                if app.screen == Screen::Home && app.is_editing_charge_limit() {
                    if handle_charge_limit_input_key(&mut app, key.code, &channels.command_tx) {
                        continue;
                    }
                }

                if app.screen == Screen::Home
                    && app.is_editing_charging_amps()
                    && handle_charging_amps_input_key(&mut app, key.code, &channels.command_tx)
                {
                    continue;
                }

                if app.screen == Screen::Home
                    && app.is_comfort_open()
                    && handle_comfort_key(&mut app, key.code, &channels.command_tx)
                {
                    continue;
                }

                if app.screen == Screen::Home && app.is_help_open() {
                    match handle_help_key(&mut app, key.code) {
                        HelpKeyResult::Handled => continue,
                        HelpKeyResult::Run(command) => {
                            if dispatch_home_command(&mut app, command, &channels) {
                                break;
                            }
                            continue;
                        }
                        HelpKeyResult::Quit => break,
                    }
                }

                if dispatch_key(&mut app, key, &channels, &auth_tx) {
                    break;
                }
            }
        }
    }

    Ok(())
}

/// Returns true if the app should quit.
fn dispatch_key(
    app: &mut App,
    key: KeyEvent,
    channels: &CommandChannels,
    auth_tx: &mpsc::UnboundedSender<Result<TokenSet>>,
) -> bool {
    let alt = key.modifiers.contains(KeyModifiers::ALT);

    match key.code {
        KeyCode::Char('q') => return true,
        KeyCode::Enter if app.screen == Screen::Auth => {
            if let Err(err) = start_login(app, auth_tx.clone()) {
                app.set_error(err);
            }
        }
        KeyCode::Char('?') if app.screen == Screen::Home => {
            app.open_help();
        }
        KeyCode::Char('c') if app.screen == Screen::Home && alt => {
            start_command(app, app.charge_toggle_request(), &channels.command_tx);
        }
        KeyCode::Char('c') if app.screen == Screen::Home && !alt => {
            start_command(app, app.climate_toggle_request(), &channels.command_tx);
        }
        KeyCode::Char('l') if app.screen == Screen::Home => {
            if let Err(err) = app.logout() {
                app.set_error(err);
            }
        }
        KeyCode::Char('r') if app.screen == Screen::Home => {
            request_vehicle_refresh(app, channels.refresh_tx.clone());
        }
        KeyCode::Up | KeyCode::Char('k') if app.screen == Screen::Home => {
            app.select_previous_vehicle();
        }
        KeyCode::Down | KeyCode::Char('j') if app.screen == Screen::Home => {
            app.select_next_vehicle();
        }
        KeyCode::Char('u') if app.screen == Screen::Home => {
            start_command(app, app.lock_toggle_request(), &channels.command_tx);
        }
        KeyCode::Char('w') if app.screen == Screen::Home => {
            start_command(app, app.window_toggle_request(), &channels.command_tx);
        }
        KeyCode::Char('s') if app.screen == Screen::Home => {
            start_command(app, app.sentry_toggle_request(), &channels.command_tx);
        }
        KeyCode::Char('t') if app.screen == Screen::Home => {
            app.begin_temp_input();
        }
        KeyCode::Char('b') if app.screen == Screen::Home => {
            app.begin_charge_limit_input();
        }
        KeyCode::Char('h') if app.screen == Screen::Home => {
            app.open_comfort();
        }
        KeyCode::Char('a') if app.screen == Screen::Home => {
            app.begin_charging_amps_input();
        }
        KeyCode::Char('p') if app.screen == Screen::Home => {
            start_command(app, app.charge_port_toggle_request(), &channels.command_tx);
        }
        _ => {}
    }

    false
}

/// Returns true if the app should quit.
fn dispatch_home_command(
    app: &mut App,
    command: HomeCommand,
    channels: &CommandChannels,
) -> bool {
    match command {
        HomeCommand::PreviousVehicle => app.select_previous_vehicle(),
        HomeCommand::NextVehicle => app.select_next_vehicle(),
        HomeCommand::Refresh => request_vehicle_refresh(app, channels.refresh_tx.clone()),
        HomeCommand::ClimateToggle => {
            start_command(app, app.climate_toggle_request(), &channels.command_tx);
        }
        HomeCommand::SetTemp => app.begin_temp_input(),
        HomeCommand::Comfort => app.open_comfort(),
        HomeCommand::SetChargeLimit => app.begin_charge_limit_input(),
        HomeCommand::SetChargingAmps => app.begin_charging_amps_input(),
        HomeCommand::ChargePortToggle => {
            start_command(app, app.charge_port_toggle_request(), &channels.command_tx);
        }
        HomeCommand::LockToggle => start_command(app, app.lock_toggle_request(), &channels.command_tx),
        HomeCommand::WindowToggle => start_command(app, app.window_toggle_request(), &channels.command_tx),
        HomeCommand::SentryToggle => start_command(app, app.sentry_toggle_request(), &channels.command_tx),
        HomeCommand::ChargeToggle => start_command(app, app.charge_toggle_request(), &channels.command_tx),
        HomeCommand::Logout => {
            if let Err(err) = app.logout() {
                app.set_error(err);
            }
        }
        HomeCommand::Quit => return true,
    }
    false
}

enum HelpKeyResult {
    Handled,
    Run(HomeCommand),
    Quit,
}

fn handle_help_key(app: &mut App, code: KeyCode) -> HelpKeyResult {
    match code {
        KeyCode::Esc => {
            app.close_help();
            HelpKeyResult::Handled
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.help_move_selection(-1);
            HelpKeyResult::Handled
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.help_move_selection(1);
            HelpKeyResult::Handled
        }
        KeyCode::Enter => match app.confirm_help_selection() {
            Some(command) => HelpKeyResult::Run(command),
            None => HelpKeyResult::Handled,
        },
        KeyCode::Char('q') => HelpKeyResult::Quit,
        _ => HelpKeyResult::Handled,
    }
}

fn handle_temp_input_key(
    app: &mut App,
    code: KeyCode,
    command_tx: &mpsc::UnboundedSender<CommandEvent>,
) -> bool {
    match code {
        KeyCode::Enter => {
            if let Some(request) = app.submit_temp_input() {
                spawn_command(request, command_tx);
            }
            true
        }
        KeyCode::Esc => {
            app.cancel_temp_input();
            true
        }
        KeyCode::Backspace => {
            app.backspace_temp_input();
            true
        }
        KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Up => {
            let delta = app
                .selected_vehicle_details()
                .map(|details| lazytesla::api::temp_adjust_step(details.temperature_units.as_deref()))
                .unwrap_or(0.5);
            app.adjust_temp_input(delta);
            true
        }
        KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Down => {
            let delta = app
                .selected_vehicle_details()
                .map(|details| lazytesla::api::temp_adjust_step(details.temperature_units.as_deref()))
                .unwrap_or(0.5);
            app.adjust_temp_input(-delta);
            true
        }
        KeyCode::Char(ch) if ch.is_ascii_digit() || ch == '.' => {
            app.append_temp_input(ch);
            true
        }
        KeyCode::Char('q') => false,
        _ => true,
    }
}

fn handle_charge_limit_input_key(
    app: &mut App,
    code: KeyCode,
    command_tx: &mpsc::UnboundedSender<CommandEvent>,
) -> bool {
    match code {
        KeyCode::Enter => {
            if let Some(request) = app.submit_charge_limit_input() {
                spawn_command(request, command_tx);
            }
            true
        }
        KeyCode::Esc => {
            app.cancel_charge_limit_input();
            true
        }
        KeyCode::Backspace => {
            app.backspace_charge_limit_input();
            true
        }
        KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Up => {
            app.adjust_charge_limit_input(i16::from(lazytesla::api::CHARGE_LIMIT_STEP));
            true
        }
        KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Down => {
            app.adjust_charge_limit_input(-i16::from(lazytesla::api::CHARGE_LIMIT_STEP));
            true
        }
        KeyCode::Char(ch) if ch.is_ascii_digit() => {
            app.append_charge_limit_input(ch);
            true
        }
        KeyCode::Char('q') => false,
        _ => true,
    }
}

/// Keys of the climate comfort screen. Returns false for a key it leaves to the caller.
fn handle_comfort_key(
    app: &mut App,
    code: KeyCode,
    command_tx: &mpsc::UnboundedSender<CommandEvent>,
) -> bool {
    let step = |app: &mut App, delta: i32, wrap: bool| {
        if let Some(request) = app.comfort_step_request(delta, wrap) {
            spawn_command(request, command_tx);
        }
    };
    match code {
        KeyCode::Esc | KeyCode::Char('h') => app.close_comfort(),
        KeyCode::Up | KeyCode::Char('k') => app.move_comfort_selection(-1),
        KeyCode::Down | KeyCode::Char('j') => app.move_comfort_selection(1),
        KeyCode::Left | KeyCode::Char('-') | KeyCode::Char('_') => step(app, -1, false),
        KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => step(app, 1, false),
        KeyCode::Enter | KeyCode::Char(' ') => step(app, 1, true),
        KeyCode::Char('q') => return false,
        _ => {}
    }
    true
}

fn handle_charging_amps_input_key(
    app: &mut App,
    code: KeyCode,
    command_tx: &mpsc::UnboundedSender<CommandEvent>,
) -> bool {
    let step = i16::from(lazytesla::api::CHARGING_AMPS_STEP);
    match code {
        KeyCode::Enter => {
            if let Some(request) = app.submit_charging_amps_input() {
                spawn_command(request, command_tx);
            }
            true
        }
        KeyCode::Esc => {
            app.cancel_charging_amps_input();
            true
        }
        KeyCode::Backspace => {
            app.backspace_charging_amps_input();
            true
        }
        KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Up => {
            app.adjust_charging_amps_input(step);
            true
        }
        KeyCode::Char('-') | KeyCode::Char('_') | KeyCode::Down => {
            app.adjust_charging_amps_input(-step);
            true
        }
        KeyCode::Char(ch) if ch.is_ascii_digit() => {
            app.append_charging_amps_input(ch);
            true
        }
        KeyCode::Char('q') => false,
        _ => true,
    }
}

/// Begin a command built from the current selection, if there is one to run.
fn start_command(
    app: &mut App,
    request: Option<CommandRequest>,
    command_tx: &mpsc::UnboundedSender<CommandEvent>,
) {
    let Some(request) = request else {
        return;
    };

    app.begin_command(&request.command);
    spawn_command(request, command_tx);
}

/// Run a command that the app has already marked as begun.
fn spawn_command(request: CommandRequest, command_tx: &mpsc::UnboundedSender<CommandEvent>) {
    tokio::spawn(run_command(request, command_tx.clone()));
}

fn request_vehicle_refresh(
    app: &mut App,
    refresh_tx: mpsc::UnboundedSender<Result<VehicleRefreshResult>>,
) {
    let Some(request) = app.vehicle_load_request() else {
        return;
    };

    app.begin_vehicle_refresh();

    tokio::spawn(async move {
        let result = refresh_vehicles(request).await;
        let _ = refresh_tx.send(result);
    });
}

fn start_login(app: &mut App, auth_tx: mpsc::UnboundedSender<Result<TokenSet>>) -> Result<()> {
    let (url, port, state) = app.start_login()?;
    let oauth = OAuthClient::new(app.config().clone());
    let timeout = app.login_timeout();

    tokio::spawn(async move {
        let result = perform_login(oauth, url, port, state, timeout).await;
        let _ = auth_tx.send(result);
    });

    Ok(())
}

async fn perform_login(
    oauth: OAuthClient,
    url: String,
    port: u16,
    state: String,
    timeout: Duration,
) -> Result<TokenSet> {
    let server = CallbackServer::start(port, state).await?;

    open::that(&url).map_err(|err| AppError::Auth(format!("failed to open browser: {err}")))?;

    let callback = server.wait_for_callback(timeout).await?;
    oauth.exchange_code(&callback.code).await
}
