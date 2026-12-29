use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};

use crate::api::{format_temp, Seat, VehicleDetails};
use crate::app::{App, VehiclesStatus};
use crate::util::{format_local_timestamp, mask_vin};

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let chunks = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(10),
        Constraint::Length(3),
        Constraint::Length(3),
    ])
    .split(area);

    draw_header(frame, chunks[0], app);
    draw_main(frame, chunks[1], app);
    draw_status(frame, chunks[2], app);
    draw_footer(frame, chunks[3], app);

    if app.is_editing_temp() {
        draw_temp_modal(frame, area, app);
    } else if app.is_editing_charge_limit() {
        draw_charge_limit_modal(frame, area, app);
    } else if app.is_editing_charging_amps() {
        draw_charging_amps_modal(frame, area, app);
    } else if app.is_comfort_open() {
        draw_comfort_modal(frame, area, app);
    } else if app.is_help_open() {
        draw_help_modal(frame, area, app);
    }
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let count = if app.vehicles.is_empty() {
        match &app.vehicles_status {
            VehiclesStatus::Loading => "refreshing...".into(),
            _ => "vehicles".into(),
        }
    } else {
        format!("{} vehicle(s)", app.vehicles.len())
    };

    let title = Paragraph::new(Line::from(vec![
        Span::styled(
            "LazyTesla",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!("  —  {count}")),
    ]))
    .block(Block::default().borders(Borders::ALL).title("Home"));

    frame.render_widget(title, area);
}

fn vehicle_panel_split(width: u16) -> (u16, u16) {
    if width < 100 {
        (25, 75)
    } else {
        (15, 85)
    }
}

fn draw_main(frame: &mut Frame, area: Rect, app: &App) {
    if app.has_cached_vehicles() {
        let (list_pct, details_pct) = vehicle_panel_split(area.width);
        let chunks = Layout::horizontal([
            Constraint::Percentage(list_pct),
            Constraint::Percentage(details_pct),
        ])
        .split(area);
        draw_vehicle_list(frame, chunks[0], app);
        draw_vehicle_details(frame, chunks[1], app);
        return;
    }

    match &app.vehicles_status {
        VehiclesStatus::Idle | VehiclesStatus::Loading => {
            let paragraph = Paragraph::new("Loading vehicles and details...")
                .block(Block::default().borders(Borders::ALL).title("Vehicles"));
            frame.render_widget(paragraph, area);
        }
        VehiclesStatus::Error(message) => {
            let mut lines = vec![
                Line::from(Span::styled(
                    "Failed to refresh",
                    Style::default().fg(Color::Red),
                )),
                Line::from(""),
            ];
            for line in wrap_message(message, 72) {
                lines.push(Line::from(line));
            }
            let paragraph = Paragraph::new(lines)
                .block(Block::default().borders(Borders::ALL).title("Vehicles"));
            frame.render_widget(paragraph, area);
        }
        VehiclesStatus::Loaded => {
            let paragraph = Paragraph::new("No vehicles found on this account.")
                .block(Block::default().borders(Borders::ALL).title("Vehicles"));
            frame.render_widget(paragraph, area);
        }
    }
}

fn draw_vehicle_list(frame: &mut Frame, area: Rect, app: &App) {
    let items: Vec<ListItem> = app
        .vehicles
        .iter()
        .enumerate()
        .map(|(index, vehicle)| {
            let style = if index == app.selected_vehicle {
                Style::default().reversed()
            } else {
                Style::default()
            };
            ListItem::new(vehicle.display_name.as_str()).style(style)
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title("Vehicles"),
    );

    frame.render_widget(list, area);
}

fn draw_vehicle_details(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::default().borders(Borders::ALL).title("Details");

    let Some(vehicle) = app.selected_vehicle() else {
        let paragraph = Paragraph::new("No vehicle selected.").block(block);
        frame.render_widget(paragraph, area);
        return;
    };

    let lines = if let Some(details) = app.selected_vehicle_details() {
        detail_lines(details)
    } else {
        vec![
            Line::from(vec![
                Span::styled(
                    vehicle.display_name.as_str(),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(""),
            Line::from(format!("State: {}", vehicle.state)),
            Line::from(format!("VIN: {}", mask_vin(&vehicle.vin))),
            Line::from(""),
            Line::from("No cached details for this vehicle."),
            Line::from("Press r to refresh."),
        ]
    };

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: true });

    frame.render_widget(paragraph, area);
}

fn detail_lines(details: &VehicleDetails) -> Vec<Line<'_>> {
    let temp_unit = details.display_temperature_unit();

    vec![
        Line::from(vec![Span::styled(
            details.display_name.as_str(),
            Style::default().add_modifier(Modifier::BOLD),
        )]),
        Line::from(""),
        Line::from(format!("State: {}", details.state)),
        Line::from(format!("VIN: {}", mask_vin(&details.vin))),
        Line::from(format!(
            "In service: {}",
            if details.in_service { "yes" } else { "no" }
        )),
        Line::from(""),
        Line::from(Span::styled("Charge", Style::default().fg(Color::Yellow))),
        Line::from(format_option_u8("Battery", details.battery_level, "%")),
        Line::from(format_option_str(
            "Charging",
            details.charging_state.as_deref(),
        )),
        Line::from(format_option_f64(
            "Range",
            details.battery_range,
            "mi",
        )),
        Line::from(format_option_f64(
            "Charge rate",
            details.charge_rate,
            "mi/h",
        )),
        Line::from(format_option_u8(
            "Charge limit",
            details.charge_limit_soc,
            "%",
        )),
        Line::from(format_option_str(
            "Charging current",
            charging_current_label(details).as_deref(),
        )),
        Line::from(format_option_str(
            "Charger",
            charger_label(details).as_deref(),
        )),
        Line::from(format_option_str(
            "Time to full",
            details
                .minutes_to_full_charge
                .filter(|minutes| *minutes > 0)
                .map(format_minutes)
                .as_deref(),
        )),
        Line::from(format_option_str(
            "Charge port",
            details
                .charge_port_door_open
                .map(|open| if open { "open" } else { "closed" }),
        )),
        Line::from(""),
        Line::from(Span::styled("Vehicle", Style::default().fg(Color::Yellow))),
        Line::from(format_option_bool("Locked", details.locked)),
        Line::from(format_option_str(
            "Windows",
            details.windows_status_label(),
        )),
        Line::from(format_option_str(
            "Doors and trunks",
            closures_label(details).as_deref(),
        )),
        Line::from(format_option_bool("Sentry mode", details.sentry_mode)),
        Line::from(format_option_str(
            "Tire pressure",
            tire_pressure_label(details).as_deref(),
        )),
        Line::from(format_option_f64("Odometer", details.odometer, "mi")),
        Line::from(format_option_str(
            "Software version",
            details.car_version.as_deref(),
        )),
        Line::from(format_option_str(
            "Software update",
            software_update_label(details).as_deref(),
        )),
        Line::from(""),
        Line::from(Span::styled("Climate", Style::default().fg(Color::Yellow))),
        Line::from(format_option_bool("Climate on", details.climate_on)),
        Line::from(format_option_f64(
            "Target temp",
            details.target_temp_setting(),
            temp_unit,
        )),
        Line::from(format_option_f64(
            "Inside temp",
            details.inside_temp,
            temp_unit,
        )),
        Line::from(format_option_f64(
            "Outside temp",
            details.outside_temp,
            temp_unit,
        )),
        Line::from(format_option_str(
            "Seat heat",
            seat_heat_label(details).as_deref(),
        )),
        Line::from(format_option_bool(
            "Steering wheel heat",
            details.steering_wheel_heater,
        )),
        Line::from(format_option_bool("Max defrost", details.max_defrost_on())),
        Line::from(format_option_str(
            "Keep climate on",
            details.keeper_mode().map(|mode| mode.label()),
        )),
        Line::from(format_option_str(
            "Overheat protection",
            details.overheat_protection().map(|mode| mode.label()),
        )),
        Line::from(""),
        Line::from(format!(
            "Updated at {}",
            format_local_timestamp(details.fetched_at)
        )),
    ]
}

/// The current the car is set to draw, with the most the connection allows when known.
fn charging_current_label(details: &VehicleDetails) -> Option<String> {
    let amps = details.charging_amps?;
    Some(match details.charging_amps_max.filter(|max| *max > 0) {
        Some(max) => format!("{amps} of {max} A"),
        None => format!("{amps} A"),
    })
}

/// What the charger is delivering right now. `None` when no power is flowing.
fn charger_label(details: &VehicleDetails) -> Option<String> {
    let power = details.charger_power.filter(|power| *power > 0.0)?;
    let mut label = format!("{power:.0} kW");
    // DC fast chargers report no current or voltage.
    if let (Some(amps), Some(volts)) = (
        details.charger_actual_current.filter(|amps| *amps > 0),
        details.charger_voltage.filter(|volts| *volts > 0),
    ) {
        label.push_str(&format!(" ({amps} A, {volts} V)"));
    }
    Some(label)
}

/// The seats whose heaters are on, such as "front left high, rear right low". `None` when
/// the car reported no seat heaters at all.
fn seat_heat_label(details: &VehicleDetails) -> Option<String> {
    let reported: Vec<(Seat, u8)> = Seat::ALL
        .into_iter()
        .filter_map(|seat| details.seat_heat(seat).map(|level| (seat, level)))
        .collect();
    if reported.is_empty() {
        return None;
    }

    let on: Vec<String> = reported
        .iter()
        .filter(|(_, level)| *level > 0)
        .map(|(seat, level)| {
            let level = match level {
                1 => "low",
                2 => "medium",
                _ => "high",
            };
            format!("{} {level}", seat.slug().replace('-', " "))
        })
        .collect();
    Some(if on.is_empty() {
        "off".into()
    } else {
        on.join(", ")
    })
}

const PSI_PER_BAR: f64 = 14.503_773_8;

/// "closed", or the doors and trunks that are open.
fn closures_label(details: &VehicleDetails) -> Option<String> {
    let open = details.open_closures()?;
    Some(if open.is_empty() {
        "closed".into()
    } else {
        format!("open: {}", open.join(", "))
    })
}

/// Pressures front left, front right, rear left, rear right, in the unit the car displays.
fn tire_pressure_label(details: &VehicleDetails) -> Option<String> {
    let pressures = details.tire_pressures()?;
    let values: Vec<String> = if details.tire_pressure_in_bar() {
        pressures.iter().map(|bar| format!("{bar:.1}")).collect()
    } else {
        pressures
            .iter()
            .map(|bar| format!("{:.0}", bar * PSI_PER_BAR))
            .collect()
    };
    let unit = if details.tire_pressure_in_bar() {
        "bar"
    } else {
        "psi"
    };
    let warning = if details.tire_pressure_warning == Some(true) {
        ", low pressure warning"
    } else {
        ""
    };
    Some(format!(
        "FL {} · FR {} · RL {} · RR {} {unit}{warning}",
        values[0], values[1], values[2], values[3]
    ))
}

/// "none", or the waiting update's version and how far along it is.
fn software_update_label(details: &VehicleDetails) -> Option<String> {
    let status = details.software_update_status.as_deref()?;
    let percent = |value: Option<u8>| value.map(|p| format!(" {p}%")).unwrap_or_default();
    let state = match status {
        "" => return Some("none".into()),
        "available" => "ready to install".to_string(),
        "scheduled" => "scheduled".to_string(),
        "downloading" => format!(
            "downloading{}",
            percent(details.software_update_download_percent)
        ),
        "downloading_wifi_wait" => "waiting for Wi-Fi".to_string(),
        "installing" => format!(
            "installing{}",
            percent(details.software_update_install_percent)
        ),
        other => other.replace('_', " "),
    };
    Some(match details.software_update_version.as_deref() {
        Some(version) => format!("{version}, {state}"),
        None => state,
    })
}

fn format_minutes(minutes: i32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, mins) => format!("{mins} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, mins) => format!("{hours} h {mins} min"),
    }
}

fn format_option_str(label: &str, value: Option<&str>) -> String {
    match value {
        Some(value) => format!("{label}: {value}"),
        None => format!("{label}: —"),
    }
}

fn format_option_u8(label: &str, value: Option<u8>, unit: &str) -> String {
    match value {
        Some(value) => format!("{label}: {value}{unit}"),
        None => format!("{label}: —"),
    }
}

fn format_option_f64(label: &str, value: Option<f64>, unit: &str) -> String {
    match value {
        Some(value) => format!("{label}: {value:.1} {unit}"),
        None => format!("{label}: —"),
    }
}

fn format_option_bool(label: &str, value: Option<bool>) -> String {
    match value {
        Some(value) => format!("{label}: {}", if value { "yes" } else { "no" }),
        None => format!("{label}: —"),
    }
}

fn draw_status(frame: &mut Frame, area: Rect, app: &App) {
    let expires = app
        .expires_at()
        .map(|time| time.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "unknown".into());

    let cache_age = app
        .details_refreshed_at
        .map(|time| time.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "not cached".into());

    let mut text: Vec<Line<'_>> = Vec::new();
    // While a modal is open, validation errors render there — keep status quiet.
    if !app.is_modal_open() {
        if app.shows_spinner() {
            text.push(Line::from(vec![
                Span::styled(app.refresh_spinner(), Style::default().fg(Color::Cyan)),
                Span::raw(" "),
                Span::raw(app.status_message.as_str()),
            ]));
        } else if !app.status_message.is_empty() {
            for line in wrap_message(&app.status_message, 72) {
                text.push(Line::from(line));
            }
        }
    }
    text.push(Line::from(format!("Details cached: {cache_age}")));
    text.push(Line::from(format!("Token expires: {expires}")));

    let paragraph = Paragraph::new(text)
        .block(Block::default().borders(Borders::ALL).title("Status"))
        .style(Style::default().fg(Color::DarkGray));

    frame.render_widget(paragraph, area);
}

fn draw_temp_modal(frame: &mut Frame, area: Rect, app: &App) {
    let Some(buffer) = app.temp_input.as_deref() else {
        return;
    };

    let details = app.selected_vehicle_details();
    let unit = details
        .map(|d| d.display_temperature_unit())
        .unwrap_or("C");
    let range = details
        .map(|d| {
            format!(
                "{}–{}°{unit}",
                format_temp(d.min_temp_display()),
                format_temp(d.max_temp_display()),
            )
        })
        .unwrap_or_else(|| "—".into());

    let error = modal_error_message(app.status_message.as_str(), "temperature");
    draw_number_modal(
        frame,
        area,
        " Set target temperature ",
        format!("{buffer}°{unit}"),
        range,
        error,
    );
}

fn draw_charge_limit_modal(frame: &mut Frame, area: Rect, app: &App) {
    let Some(buffer) = app.charge_limit_input.as_deref() else {
        return;
    };

    let details = app.selected_vehicle_details();
    let range = details
        .map(|d| {
            let bounds = d.charge_limit_bounds();
            format!("{}–{}%", bounds.min, bounds.max)
        })
        .unwrap_or_else(|| "50–100%".into());

    let error = modal_error_message(app.status_message.as_str(), "charge limit");
    draw_number_modal(
        frame,
        area,
        " Set charge limit ",
        format!("{buffer}%"),
        range,
        error,
    );
}

fn draw_charging_amps_modal(frame: &mut Frame, area: Rect, app: &App) {
    let Some(buffer) = app.charging_amps_input.as_deref() else {
        return;
    };

    let range = app
        .selected_vehicle_details()
        .map(|d| {
            let bounds = d.charging_amps_bounds();
            format!("{}–{} A", bounds.min, bounds.max)
        })
        .unwrap_or_else(|| "—".into());

    let error = modal_error_message(app.status_message.as_str(), "charging amps");
    draw_number_modal(
        frame,
        area,
        " Set charging current ",
        format!("{buffer} A"),
        range,
        error,
    );
}

/// The small centred box used to type one number: the value, its allowed range, and an
/// error line when the last entry was rejected.
fn draw_number_modal(
    frame: &mut Frame,
    area: Rect,
    title: &'static str,
    value: String,
    range: String,
    error: Option<&str>,
) {
    let height = if error.is_some() { 9 } else { 7 };
    let width = 48u16.min(area.width.saturating_sub(2).max(20));
    let modal_area = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(
            title,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .title_bottom(modal_step_hints());

    let inner = block.inner(modal_area);
    frame.render_widget(block, modal_area);

    let mut lines = vec![
        Line::from(""),
        Line::from(Span::styled(
            value,
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("Range: ", Style::default().fg(Color::DarkGray)),
            Span::raw(range),
        ]),
    ];

    if let Some(err) = error {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            err.to_string(),
            Style::default().fg(Color::Red),
        )));
    }

    let paragraph = Paragraph::new(lines).alignment(ratatui::layout::Alignment::Center);
    frame.render_widget(paragraph, inner);
}

fn modal_step_hints() -> Line<'static> {
    Line::from(vec![
        Span::raw("[ "),
        Span::styled("+/-/↑/↓", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" step  "),
        Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" send  "),
        Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" cancel ]"),
    ])
    .centered()
}

fn modal_error_message<'a>(status: &'a str, keyword: &str) -> Option<&'a str> {
    let msg = status.trim();
    if msg.is_empty() {
        None
    } else if msg.contains(keyword) || msg.contains("invalid") || msg.starts_with("enter ") {
        Some(msg)
    } else {
        None
    }
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width, height)
}

fn draw_comfort_modal(frame: &mut Frame, area: Rect, app: &App) {
    let Some(details) = app.selected_vehicle_details() else {
        return;
    };
    let rows = app.comfort_rows();
    let selected = app.comfort_selection.unwrap_or(0);
    // Seat and wheel heaters only run while the climate does.
    let climate_off = details.climate_on != Some(true);

    let height = (rows.len() as u16)
        .saturating_add(if climate_off { 4 } else { 2 })
        .min(area.height.saturating_sub(2))
        .max(6);
    let width = 52u16.min(area.width.saturating_sub(2).max(30));
    let modal_area = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_area);

    let hints = Line::from(vec![
        Span::raw("[ "),
        Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" move  "),
        Span::styled("←/→", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" change  "),
        Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" close ]"),
    ])
    .centered();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(
            " Climate comfort ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .title_bottom(hints);

    let inner = block.inner(modal_area);
    frame.render_widget(block, modal_area);

    let label_width = (inner.width as usize).saturating_sub(16);
    let mut items: Vec<ListItem> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let options = row.options(details);
            let value = row
                .current(details)
                .and_then(|current| options.get(current).copied())
                .unwrap_or("—");
            let line = format!(" {:<label_width$} ‹ {:^9} ›", row.label(), value);
            let style = if index == selected {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            ListItem::new(line).style(style)
        })
        .collect();

    if climate_off {
        items.push(ListItem::new(""));
        items.push(
            ListItem::new(" Seat and wheel heat need the climate on (c).")
                .style(Style::default().fg(Color::DarkGray)),
        );
    }

    frame.render_widget(List::new(items), inner);
}

fn draw_help_modal(frame: &mut Frame, area: Rect, app: &App) {
    let entries = app.help_entries();
    let selected = app.help_selected_index().unwrap_or(0);

    let height = (entries.len() as u16)
        .saturating_add(4)
        .min(area.height.saturating_sub(2))
        .max(8);
    let width = 56u16.min(area.width.saturating_sub(2).max(30));
    let modal_area = centered_rect(width, height, area);

    frame.render_widget(Clear, modal_area);

    let hints = Line::from(vec![
        Span::raw("[ "),
        Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" move  "),
        Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" run  "),
        Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(" close ]"),
    ])
    .centered();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(
            " Hotkeys ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ))
        .title_bottom(hints);

    let inner = block.inner(modal_area);
    frame.render_widget(block, modal_area);

    let items: Vec<ListItem> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let style = if index == selected {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let line = format!(" {:<10}  {}", entry.keys, entry.description);
            ListItem::new(line).style(style)
        })
        .collect();

    let list = List::new(items);
    frame.render_widget(list, inner);
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let help = if app.is_comfort_open() {
        Paragraph::new(Line::from(vec![
            Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" move   "),
            Span::styled("←/→", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" change   "),
            Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" next value   "),
            Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" close   "),
            Span::styled("q", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" quit"),
        ]))
    } else if app.is_help_open() {
        Paragraph::new(Line::from(vec![
            Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" move   "),
            Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" run   "),
            Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" close   "),
            Span::styled("q", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" quit"),
        ]))
    } else if app.is_editing_temp()
        || app.is_editing_charge_limit()
        || app.is_editing_charging_amps()
    {
        Paragraph::new(Line::from(vec![
            Span::styled("digits", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" type   "),
            Span::styled("+/-/↑/↓", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" step   "),
            Span::styled("Enter", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" send   "),
            Span::styled("Esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" cancel"),
        ]))
    } else {
        Paragraph::new(Line::from(vec![
            Span::styled("↑/k", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" up   "),
            Span::styled("↓/j", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" down   "),
            Span::styled("r", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" refresh   "),
            Span::styled("c", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" climate   "),
            Span::styled("t", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" temp   "),
            Span::styled("h", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" comfort   "),
            Span::styled("b", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" limit   "),
            Span::styled("a", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" amps   "),
            Span::styled("p", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" port   "),
            Span::styled("u", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" lock   "),
            Span::styled("w", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" windows   "),
            Span::styled("s", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" sentry   "),
            Span::styled("?", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" help   "),
            Span::styled("q", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" quit"),
        ]))
    }
    .block(Block::default().borders(Borders::ALL).title("Keys"));

    frame.render_widget(help, area);
}

fn wrap_message(message: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in message.split('\n') {
        let mut start = 0;
        while start < paragraph.len() {
            let end = (start + width).min(paragraph.len());
            let mut slice_end = end;
            if end < paragraph.len() {
                if let Some(space) = paragraph[start..end].rfind(' ') {
                    slice_end = start + space;
                }
            }
            if slice_end == start {
                slice_end = end;
            }
            lines.push(paragraph[start..slice_end].trim().to_string());
            start = slice_end;
            while start < paragraph.len() && paragraph.as_bytes()[start] == b' ' {
                start += 1;
            }
        }
        if paragraph.is_empty() {
            lines.push(String::new());
        }
    }
    lines
}
#[cfg(test)]
mod tests {
    use super::*;

    fn details(json: serde_json::Value) -> VehicleDetails {
        let mut base = serde_json::json!({
            "vin": "5YJSA11111111111", "display_name": "Car 1", "state": "online",
            "in_service": false, "battery_level": null, "charging_state": null,
            "battery_range": null, "charge_limit_soc": null, "locked": null,
            "odometer": null, "car_version": null, "inside_temp": null, "outside_temp": null,
            "climate_on": null, "driver_temp_setting": null, "passenger_temp_setting": null,
            "min_avail_temp_celsius": null, "max_avail_temp_celsius": null,
            "temperature_units": null, "fetched_at": "2026-12-22T00:00:00Z"
        });
        base.as_object_mut()
            .unwrap()
            .extend(json.as_object().unwrap().clone());
        serde_json::from_value(base).expect("details")
    }

    #[test]
    fn seat_heat_label_names_only_the_seats_that_are_on() {
        let some_on = details(serde_json::json!({
            "seat_heater_left": 3, "seat_heater_right": 0, "seat_heater_rear_right": 1
        }));
        assert_eq!(
            seat_heat_label(&some_on).as_deref(),
            Some("front left high, rear right low")
        );

        let all_off = details(serde_json::json!({ "seat_heater_left": 0, "seat_heater_right": 0 }));
        assert_eq!(seat_heat_label(&all_off).as_deref(), Some("off"));

        assert_eq!(seat_heat_label(&details(serde_json::json!({}))), None);
    }

    #[test]
    fn minutes_read_as_hours_and_minutes() {
        assert_eq!(format_minutes(45), "45 min");
        assert_eq!(format_minutes(120), "2 h");
        assert_eq!(format_minutes(95), "1 h 35 min");
    }

    #[test]
    fn closures_label_lists_what_is_open() {
        let mut details = details(serde_json::json!({}));
        assert_eq!(closures_label(&details), None);
        details.driver_front_door_open = Some(false);
        details.trunk_open = Some(false);
        assert_eq!(closures_label(&details).as_deref(), Some("closed"));
        details.driver_front_door_open = Some(true);
        details.trunk_open = Some(true);
        assert_eq!(
            closures_label(&details).as_deref(),
            Some("open: driver door, trunk")
        );
    }

    #[test]
    fn tire_pressure_label_follows_the_cars_unit() {
        let mut details = details(serde_json::json!({}));
        assert_eq!(tire_pressure_label(&details), None);
        details.tire_pressure_fl = Some(2.85);
        details.tire_pressure_fr = Some(2.875);
        details.tire_pressure_rl = Some(2.825);
        details.tire_pressure_rr = Some(2.875);
        assert_eq!(
            tire_pressure_label(&details).as_deref(),
            Some("FL 41 · FR 42 · RL 41 · RR 42 psi")
        );
        details.tire_pressure_units = Some("Bar".into());
        details.tire_pressure_warning = Some(true);
        assert_eq!(
            tire_pressure_label(&details).as_deref(),
            Some("FL 2.9 · FR 2.9 · RL 2.8 · RR 2.9 bar, low pressure warning")
        );
    }

    #[test]
    fn software_update_label_describes_the_waiting_update() {
        let mut details = details(serde_json::json!({}));
        assert_eq!(software_update_label(&details), None);
        details.software_update_status = Some(String::new());
        assert_eq!(software_update_label(&details).as_deref(), Some("none"));
        details.software_update_status = Some("available".into());
        details.software_update_version = Some("2026.44.25.15".into());
        assert_eq!(
            software_update_label(&details).as_deref(),
            Some("2026.44.25.15, ready to install")
        );
        details.software_update_status = Some("installing".into());
        details.software_update_install_percent = Some(40);
        assert_eq!(
            software_update_label(&details).as_deref(),
            Some("2026.44.25.15, installing 40%")
        );
    }

    #[test]
    fn charger_label_shows_power_and_ac_current() {
        let ac = details(serde_json::json!({
            "charger_power": 7.0, "charger_actual_current": 32, "charger_voltage": 240
        }));
        assert_eq!(charger_label(&ac).as_deref(), Some("7 kW (32 A, 240 V)"));

        let dc = details(serde_json::json!({
            "charger_power": 150.0, "charger_actual_current": 0, "charger_voltage": 400
        }));
        assert_eq!(charger_label(&dc).as_deref(), Some("150 kW"));

        let idle = details(serde_json::json!({ "charger_power": 0.0 }));
        assert_eq!(charger_label(&idle), None);
    }

    #[test]
    fn charging_current_label_includes_the_limit_when_known() {
        let plugged = details(serde_json::json!({ "charging_amps": 32, "charging_amps_max": 48 }));
        assert_eq!(charging_current_label(&plugged).as_deref(), Some("32 of 48 A"));

        let unplugged = details(serde_json::json!({ "charging_amps": 32, "charging_amps_max": 0 }));
        assert_eq!(charging_current_label(&unplugged).as_deref(), Some("32 A"));
    }
}
