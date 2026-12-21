use prost::Message;

use crate::vehicle_command::error::Result;
use crate::vehicle_command::proto::car_server::{
    action::ActionMsg, vehicle_action::VehicleActionMsg, Action, VehicleAction,
    VehicleControlSetSentryModeAction,
};

pub fn build_sentry_mode_action(on: bool) -> Result<Vec<u8>> {
    let action = Action {
        action_msg: Some(ActionMsg::VehicleAction(VehicleAction {
            vehicle_action_msg: Some(VehicleActionMsg::VehicleControlSetSentryModeAction(
                VehicleControlSetSentryModeAction { on },
            )),
        })),
    };
    let mut buf = Vec::new();
    action.encode(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_on(payload: &[u8]) -> bool {
        let decoded = Action::decode(payload).expect("decode");
        match decoded.action_msg {
            Some(ActionMsg::VehicleAction(vehicle_action)) => {
                match vehicle_action.vehicle_action_msg {
                    Some(VehicleActionMsg::VehicleControlSetSentryModeAction(sentry)) => sentry.on,
                    other => panic!("unexpected action: {other:?}"),
                }
            }
            other => panic!("unexpected action msg: {other:?}"),
        }
    }

    #[test]
    fn enable_marshals_set_sentry_mode_action() {
        let payload = build_sentry_mode_action(true).expect("marshal on");
        assert!(decode_on(&payload));
    }

    #[test]
    fn disable_marshals_set_sentry_mode_action() {
        let payload = build_sentry_mode_action(false).expect("marshal off");
        assert!(!decode_on(&payload));
    }
}
