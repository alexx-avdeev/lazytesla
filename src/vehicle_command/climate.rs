use prost::Message;

use crate::vehicle_command::error::Result;
use crate::vehicle_command::proto::car_server::{
    action::ActionMsg,
    hvac_temperature_adjustment_action::{self, temperature::Type as TemperatureType},
    vehicle_action::VehicleActionMsg,
    hvac_seat_heater_actions::{
        hvac_seat_heater_action::{SeatHeaterLevel, SeatPosition},
        HvacSeatHeaterAction,
    },
    Action, HvacAutoAction, HvacClimateKeeperAction, HvacSeatHeaterActions,
    HvacSetPreconditioningMaxAction, HvacSteeringWheelHeaterAction,
    HvacTemperatureAdjustmentAction, SetCabinOverheatProtectionAction, VehicleAction, Void,
};
use crate::vehicle_command::VehicleCommandError;

pub fn build_set_temp_action(driver_celsius: f32, passenger_celsius: f32) -> Result<Vec<u8>> {
    let action = Action {
        action_msg: Some(ActionMsg::VehicleAction(VehicleAction {
            vehicle_action_msg: Some(VehicleActionMsg::HvacTemperatureAdjustmentAction(
                HvacTemperatureAdjustmentAction {
                    driver_temp_celsius: driver_celsius,
                    passenger_temp_celsius: passenger_celsius,
                    level: Some(hvac_temperature_adjustment_action::Temperature {
                        r#type: Some(TemperatureType::TempMax(Void {})),
                    }),
                    hvac_temperature_zone: Vec::new(),
                    ..Default::default()
                },
            )),
        })),
    };
    let mut buf = Vec::new();
    action.encode(&mut buf)?;
    Ok(buf)
}

pub fn build_climate_action(power_on: bool) -> Result<Vec<u8>> {
    let action = Action {
        action_msg: Some(ActionMsg::VehicleAction(VehicleAction {
            vehicle_action_msg: Some(VehicleActionMsg::HvacAutoAction(HvacAutoAction {
                power_on,
                manual_override: false,
            })),
        })),
    };
    let mut buf = Vec::new();
    action.encode(&mut buf)?;
    Ok(buf)
}

/// `seat_index` is the Fleet API's `seat_position` (0 front left, 1 front right, 2 rear
/// left, 4 rear center, 5 rear right); `level` is 0 (off) to 3.
pub fn build_seat_heater_action(seat_index: u8, level: u8) -> Result<Vec<u8>> {
    let seat_position = match seat_index {
        0 => SeatPosition::CarSeatFrontLeft(Void {}),
        1 => SeatPosition::CarSeatFrontRight(Void {}),
        2 => SeatPosition::CarSeatRearLeft(Void {}),
        4 => SeatPosition::CarSeatRearCenter(Void {}),
        5 => SeatPosition::CarSeatRearRight(Void {}),
        other => {
            return Err(VehicleCommandError::Protocol(format!(
                "unknown seat position: {other}"
            )))
        }
    };
    let seat_heater_level = match level {
        0 => SeatHeaterLevel::SeatHeaterOff(Void {}),
        1 => SeatHeaterLevel::SeatHeaterLow(Void {}),
        2 => SeatHeaterLevel::SeatHeaterMed(Void {}),
        3 => SeatHeaterLevel::SeatHeaterHigh(Void {}),
        other => {
            return Err(VehicleCommandError::Protocol(format!(
                "unknown seat heater level: {other}"
            )))
        }
    };

    encode_vehicle_action(VehicleActionMsg::HvacSeatHeaterActions(
        HvacSeatHeaterActions {
            hvac_seat_heater_action: vec![HvacSeatHeaterAction {
                seat_heater_level: Some(seat_heater_level),
                seat_position: Some(seat_position),
            }],
        },
    ))
}

pub fn build_steering_wheel_heater_action(power_on: bool) -> Result<Vec<u8>> {
    encode_vehicle_action(VehicleActionMsg::HvacSteeringWheelHeaterAction(
        HvacSteeringWheelHeaterAction { power_on },
    ))
}

/// Max defrost.
pub fn build_preconditioning_max_action(on: bool) -> Result<Vec<u8>> {
    encode_vehicle_action(VehicleActionMsg::HvacSetPreconditioningMaxAction(
        HvacSetPreconditioningMaxAction {
            on,
            manual_override: false,
            manual_override_mode: Vec::new(),
        },
    ))
}

/// `mode` is 0 off, 1 keep, 2 dog, 3 camp: the values of the protocol's enum.
pub fn build_climate_keeper_action(mode: u8) -> Result<Vec<u8>> {
    encode_vehicle_action(VehicleActionMsg::HvacClimateKeeperAction(
        HvacClimateKeeperAction {
            climate_keeper_action: i32::from(mode),
            manual_override: false,
        },
    ))
}

pub fn build_cabin_overheat_protection_action(on: bool, fan_only: bool) -> Result<Vec<u8>> {
    encode_vehicle_action(VehicleActionMsg::SetCabinOverheatProtectionAction(
        SetCabinOverheatProtectionAction { on, fan_only },
    ))
}

fn encode_vehicle_action(message: VehicleActionMsg) -> Result<Vec<u8>> {
    let action = Action {
        action_msg: Some(ActionMsg::VehicleAction(VehicleAction {
            vehicle_action_msg: Some(message),
        })),
    };
    let mut buf = Vec::new();
    action.encode(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_vehicle_action(payload: &[u8]) -> VehicleActionMsg {
        match Action::decode(payload).expect("decode").action_msg {
            Some(ActionMsg::VehicleAction(vehicle_action)) => {
                vehicle_action.vehicle_action_msg.expect("vehicle action")
            }
            other => panic!("unexpected action msg: {other:?}"),
        }
    }

    #[test]
    fn seat_heater_marshals_one_seat_and_level() {
        let payload = build_seat_heater_action(5, 2).expect("marshal seat heater");
        match decode_vehicle_action(&payload) {
            VehicleActionMsg::HvacSeatHeaterActions(actions) => {
                assert_eq!(actions.hvac_seat_heater_action.len(), 1);
                let action = &actions.hvac_seat_heater_action[0];
                assert!(matches!(
                    action.seat_position,
                    Some(SeatPosition::CarSeatRearRight(_))
                ));
                assert!(matches!(
                    action.seat_heater_level,
                    Some(SeatHeaterLevel::SeatHeaterMed(_))
                ));
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn seat_heater_rejects_unknown_seat_and_level() {
        assert!(build_seat_heater_action(3, 1).is_err());
        assert!(build_seat_heater_action(0, 4).is_err());
    }

    #[test]
    fn comfort_toggles_marshal_their_actions() {
        match decode_vehicle_action(&build_steering_wheel_heater_action(true).unwrap()) {
            VehicleActionMsg::HvacSteeringWheelHeaterAction(action) => assert!(action.power_on),
            other => panic!("unexpected action: {other:?}"),
        }
        match decode_vehicle_action(&build_preconditioning_max_action(true).unwrap()) {
            VehicleActionMsg::HvacSetPreconditioningMaxAction(action) => assert!(action.on),
            other => panic!("unexpected action: {other:?}"),
        }
        match decode_vehicle_action(&build_climate_keeper_action(2).unwrap()) {
            VehicleActionMsg::HvacClimateKeeperAction(action) => {
                assert_eq!(action.climate_keeper_action, 2);
            }
            other => panic!("unexpected action: {other:?}"),
        }
        match decode_vehicle_action(&build_cabin_overheat_protection_action(true, true).unwrap()) {
            VehicleActionMsg::SetCabinOverheatProtectionAction(action) => {
                assert!(action.on && action.fan_only);
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[test]
    fn climate_on_marshals_hvac_auto_action() {
        let payload = build_climate_action(true).expect("marshal climate on");
        assert!(!payload.is_empty());
        let decoded = Action::decode(payload.as_slice()).expect("decode action");
        match decoded.action_msg {
            Some(ActionMsg::VehicleAction(vehicle_action)) => match vehicle_action.vehicle_action_msg {
                Some(VehicleActionMsg::HvacAutoAction(hvac)) => assert!(hvac.power_on),
                other => panic!("unexpected action: {other:?}"),
            },
            other => panic!("unexpected action msg: {other:?}"),
        }
    }

    #[test]
    fn set_temp_marshals_hvac_temperature_adjustment_action() {
        let payload = build_set_temp_action(22.0, 22.0).expect("marshal set temp");
        let decoded = Action::decode(payload.as_slice()).expect("decode action");
        match decoded.action_msg {
            Some(ActionMsg::VehicleAction(vehicle_action)) => {
                match vehicle_action.vehicle_action_msg {
                    Some(VehicleActionMsg::HvacTemperatureAdjustmentAction(hvac)) => {
                        assert!((hvac.driver_temp_celsius - 22.0).abs() < f32::EPSILON);
                        assert!((hvac.passenger_temp_celsius - 22.0).abs() < f32::EPSILON);
                    }
                    other => panic!("unexpected action: {other:?}"),
                }
            }
            other => panic!("unexpected action msg: {other:?}"),
        }
    }

    #[test]
    fn climate_off_marshals_power_on_false() {
        let payload = build_climate_action(false).expect("marshal climate off");
        let decoded = Action::decode(payload.as_slice()).expect("decode action");
        match decoded.action_msg {
            Some(ActionMsg::VehicleAction(vehicle_action)) => match vehicle_action.vehicle_action_msg {
                Some(VehicleActionMsg::HvacAutoAction(hvac)) => assert!(!hvac.power_on),
                other => panic!("unexpected action: {other:?}"),
            },
            other => panic!("unexpected action msg: {other:?}"),
        }
    }
}