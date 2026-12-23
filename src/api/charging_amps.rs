/// Lowest charging current the app offers. Tesla accepts less, but below 5 A the car only
/// applies the value when the command is sent twice.
pub const MIN_CHARGING_AMPS: u8 = 5;
/// Used when the car has not reported what the connection allows. 48 A is the most a
/// Wall Connector delivers to current cars; the car clamps anything it cannot do.
pub const DEFAULT_MAX_CHARGING_AMPS: u8 = 48;
/// Highest value any Tesla has accepted (old dual-charger Model S).
pub const HIGHEST_CHARGING_AMPS: u8 = 80;
pub const CHARGING_AMPS_STEP: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChargingAmpsBounds {
    pub min: u8,
    pub max: u8,
}

/// `max_avail` is `charge_current_request_max` from vehicle data. It is 0 or missing when
/// nothing is plugged in.
pub fn resolve_charging_amps_bounds(max_avail: Option<u8>) -> ChargingAmpsBounds {
    let max = max_avail
        .filter(|max| *max >= MIN_CHARGING_AMPS)
        .unwrap_or(DEFAULT_MAX_CHARGING_AMPS);
    ChargingAmpsBounds {
        min: MIN_CHARGING_AMPS,
        max,
    }
}

pub fn clamp_charging_amps(value: i16, bounds: ChargingAmpsBounds) -> u8 {
    value.clamp(i16::from(bounds.min), i16::from(bounds.max)) as u8
}

pub fn parse_charging_amps(input: &str, bounds: ChargingAmpsBounds) -> Result<u8, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("enter charging amps".into());
    }

    let value: u8 = trimmed
        .parse()
        .map_err(|_| format!("invalid charging amps: {trimmed}"))?;

    if !(bounds.min..=bounds.max).contains(&value) {
        return Err(format!(
            "charging amps must be between {} A and {} A",
            bounds.min, bounds.max
        ));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_use_what_the_car_reports() {
        assert_eq!(resolve_charging_amps_bounds(Some(32)).max, 32);
    }

    #[test]
    fn bounds_fall_back_when_unplugged_or_unknown() {
        assert_eq!(resolve_charging_amps_bounds(Some(0)).max, DEFAULT_MAX_CHARGING_AMPS);
        assert_eq!(resolve_charging_amps_bounds(None).max, DEFAULT_MAX_CHARGING_AMPS);
    }

    #[test]
    fn parse_accepts_in_range_and_rejects_outside() {
        let bounds = resolve_charging_amps_bounds(Some(32));
        assert_eq!(parse_charging_amps("16", bounds).unwrap(), 16);
        assert!(parse_charging_amps("40", bounds).is_err());
        assert!(parse_charging_amps("3", bounds).is_err());
        assert!(parse_charging_amps("", bounds).is_err());
    }

    #[test]
    fn clamp_respects_bounds() {
        let bounds = resolve_charging_amps_bounds(Some(32));
        assert_eq!(clamp_charging_amps(33, bounds), 32);
        assert_eq!(clamp_charging_amps(4, bounds), 5);
    }
}
