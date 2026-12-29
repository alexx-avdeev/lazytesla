//! The climate comfort screen: one row per setting, changed with the arrow keys.

use crate::api::{
    ClimateKeeperMode, ComfortAction, OverheatProtection, Seat, VehicleDetails,
    MAX_SEAT_HEAT_LEVEL,
};

/// One line of the comfort screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComfortRow {
    SeatHeat(Seat),
    SteeringWheelHeat,
    MaxDefrost,
    Keeper,
    OverheatProtection,
}

/// The rows to show for a car: only the seats and the steering wheel heater it reported.
pub fn rows(details: &VehicleDetails) -> Vec<ComfortRow> {
    let mut rows: Vec<ComfortRow> = Seat::ALL
        .into_iter()
        .filter(|seat| details.seat_heat(*seat).is_some())
        .map(ComfortRow::SeatHeat)
        .collect();
    if details.steering_wheel_heater.is_some() {
        rows.push(ComfortRow::SteeringWheelHeat);
    }
    rows.extend([
        ComfortRow::MaxDefrost,
        ComfortRow::Keeper,
        ComfortRow::OverheatProtection,
    ]);
    rows
}

impl ComfortRow {
    pub fn label(self) -> &'static str {
        match self {
            Self::SeatHeat(seat) => seat.label(),
            Self::SteeringWheelHeat => "Steering wheel heat",
            Self::MaxDefrost => "Max defrost",
            Self::Keeper => "Keep climate on",
            Self::OverheatProtection => "Cabin overheat protection",
        }
    }

    /// The values this row can take, in order, as shown on the screen.
    pub fn options(self, details: &VehicleDetails) -> Vec<&'static str> {
        match self {
            Self::SeatHeat(_) => vec!["off", "low", "medium", "high"],
            Self::SteeringWheelHeat | Self::MaxDefrost => vec!["off", "on"],
            Self::Keeper => ClimateKeeperMode::ALL.iter().map(|m| m.label()).collect(),
            Self::OverheatProtection => overheat_options(details)
                .iter()
                .map(|m| m.label())
                .collect(),
        }
    }

    /// Index into [`Self::options`] of the current value. `None` if the car has not said.
    pub fn current(self, details: &VehicleDetails) -> Option<usize> {
        match self {
            Self::SeatHeat(seat) => details
                .seat_heat(seat)
                .map(|level| usize::from(level.min(MAX_SEAT_HEAT_LEVEL))),
            Self::SteeringWheelHeat => details.steering_wheel_heater.map(usize::from),
            Self::MaxDefrost => details.max_defrost_on().map(usize::from),
            Self::Keeper => details
                .keeper_mode()
                .and_then(|mode| ClimateKeeperMode::ALL.iter().position(|m| *m == mode)),
            Self::OverheatProtection => details
                .overheat_protection()
                .and_then(|mode| overheat_options(details).iter().position(|m| *m == mode)),
        }
    }

    /// The command that moves this row `delta` options along. With `wrap` the last option
    /// is followed by the first; without it the ends stop. `None` when nothing would change.
    /// An unknown current value counts as the first option.
    pub fn step(self, details: &VehicleDetails, delta: i32, wrap: bool) -> Option<ComfortAction> {
        let count = self.options(details).len() as i32;
        let known = self.current(details);
        let current = known.unwrap_or(0) as i32;
        let next = if wrap {
            (current + delta).rem_euclid(count)
        } else {
            (current + delta).clamp(0, count - 1)
        };
        if known.is_some() && next == current {
            return None;
        }
        let next = next as usize;

        Some(match self {
            Self::SeatHeat(seat) => ComfortAction::SeatHeat {
                seat,
                level: next as u8,
            },
            Self::SteeringWheelHeat => ComfortAction::SteeringWheelHeat(next == 1),
            Self::MaxDefrost => ComfortAction::MaxDefrost(next == 1),
            Self::Keeper => ComfortAction::Keeper(ClimateKeeperMode::ALL[next]),
            Self::OverheatProtection => {
                ComfortAction::OverheatProtection(overheat_options(details)[next])
            }
        })
    }
}

/// Fan-only overheat protection is offered only on cars that say they support it.
fn overheat_options(details: &VehicleDetails) -> Vec<OverheatProtection> {
    let fan_only = details.supports_fan_only_cabin_overheat_protection == Some(true)
        || details.overheat_protection() == Some(OverheatProtection::FanOnly);
    OverheatProtection::ALL
        .into_iter()
        .filter(|mode| fan_only || *mode != OverheatProtection::FanOnly)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(extra: serde_json::Value) -> VehicleDetails {
        let mut base = serde_json::json!({
            "vin": "5YJSA11111111111", "display_name": "Car 1", "state": "online",
            "in_service": false, "battery_level": null, "charging_state": null,
            "battery_range": null, "charge_limit_soc": null, "locked": null,
            "odometer": null, "car_version": null, "inside_temp": null, "outside_temp": null,
            "climate_on": null, "driver_temp_setting": null, "passenger_temp_setting": null,
            "min_avail_temp_celsius": null, "max_avail_temp_celsius": null,
            "temperature_units": null, "fetched_at": "2026-12-25T00:00:00Z"
        });
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_value(base).expect("details")
    }

    #[test]
    fn rows_list_only_the_heaters_the_car_reported() {
        let car = details(serde_json::json!({
            "seat_heater_left": 0, "seat_heater_right": 0, "steering_wheel_heater": false
        }));
        assert_eq!(
            rows(&car),
            vec![
                ComfortRow::SeatHeat(Seat::FrontLeft),
                ComfortRow::SeatHeat(Seat::FrontRight),
                ComfortRow::SteeringWheelHeat,
                ComfortRow::MaxDefrost,
                ComfortRow::Keeper,
                ComfortRow::OverheatProtection,
            ]
        );
        assert_eq!(rows(&details(serde_json::json!({}))).len(), 3);
    }

    #[test]
    fn seat_heat_steps_between_off_and_high_and_stops_at_the_ends() {
        let car = details(serde_json::json!({ "seat_heater_left": 3 }));
        let row = ComfortRow::SeatHeat(Seat::FrontLeft);

        assert_eq!(row.step(&car, 1, false), None);
        assert_eq!(
            row.step(&car, -1, false),
            Some(ComfortAction::SeatHeat { seat: Seat::FrontLeft, level: 2 })
        );
        assert_eq!(
            row.step(&car, 1, true),
            Some(ComfortAction::SeatHeat { seat: Seat::FrontLeft, level: 0 })
        );
    }

    #[test]
    fn toggles_and_modes_step_to_the_next_option() {
        let car = details(serde_json::json!({
            "steering_wheel_heater": false, "defrost_mode": 0, "climate_keeper_mode": "off",
            "cabin_overheat_protection": "On"
        }));

        assert_eq!(
            ComfortRow::SteeringWheelHeat.step(&car, 1, true),
            Some(ComfortAction::SteeringWheelHeat(true))
        );
        assert_eq!(
            ComfortRow::MaxDefrost.step(&car, 1, false),
            Some(ComfortAction::MaxDefrost(true))
        );
        assert_eq!(
            ComfortRow::Keeper.step(&car, 2, false),
            Some(ComfortAction::Keeper(ClimateKeeperMode::Dog))
        );
        // No fan-only support reported: "on" is the last option.
        assert_eq!(ComfortRow::OverheatProtection.step(&car, 1, false), None);
        assert_eq!(
            ComfortRow::OverheatProtection.step(&car, 1, true),
            Some(ComfortAction::OverheatProtection(OverheatProtection::Off))
        );
    }

    #[test]
    fn fan_only_is_offered_when_the_car_supports_it() {
        let car = details(serde_json::json!({
            "cabin_overheat_protection": "On",
            "supports_fan_only_cabin_overheat_protection": true
        }));
        assert_eq!(
            ComfortRow::OverheatProtection.step(&car, 1, false),
            Some(ComfortAction::OverheatProtection(OverheatProtection::FanOnly))
        );
    }

    #[test]
    fn an_unknown_value_can_still_be_set() {
        let car = details(serde_json::json!({}));
        assert_eq!(ComfortRow::MaxDefrost.current(&car), None);
        assert_eq!(
            ComfortRow::MaxDefrost.step(&car, 1, false),
            Some(ComfortAction::MaxDefrost(true))
        );
    }
}
