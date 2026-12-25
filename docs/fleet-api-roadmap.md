# Fleet API coverage and roadmap

Survey of what the Tesla Fleet API offers compared with what lazytesla implements, and a
draft plan for closing the gap. Written 2026-12-20 from Tesla's endpoint documentation:

- <https://developer.tesla.com/docs/fleet-api/endpoints/vehicle-commands> (72 commands)
- <https://developer.tesla.com/docs/fleet-api/endpoints/vehicle-endpoints> (27 endpoints)
- <https://developer.tesla.com/docs/fleet-api/endpoints/charging-endpoints> (3 endpoints)
- <https://developer.tesla.com/docs/fleet-api/endpoints/user-endpoints> (3 endpoints)

lazytesla uses 6 of those endpoints and 18 of the 72 vehicle commands.

## Implemented today

| Area | What | Status |
|---|---|---|
| Endpoints | vehicle list, `vehicle_data`, `vehicle_data_cached`, `wake_up`, `signed_command`, partner registration | on `master` |
| Climate | `auto_conditioning_start` / `auto_conditioning_stop`, `set_temps` | on `master` |
| Climate | `remote_seat_heater_request`, `remote_steering_wheel_heater_request`, `set_preconditioning_max`, `set_climate_keeper_mode`, `set_cabin_overheat_protection` | on `master` |
| Charging | `set_charge_limit` | on `master` |
| Charging | `charge_start` / `charge_stop`, restart of a `Complete` session | on `master` |
| Charging | `set_charging_amps`, `charge_port_door_open` / `charge_port_door_close` | on `master` |
| Access | `door_lock` / `door_unlock` | on `master` |
| Body | `window_control` (vent / close) | on `master` |
| Security | `set_sentry_mode` | on `master` |

OAuth scopes requested (`src/config.rs`):
`openid offline_access user_data vehicle_device_data vehicle_cmds vehicle_charging_cmds`.

## Not yet implemented

"Native ready" means the message already exists in `proto/car_server.proto`, so the command
can go over the signed Vehicle Command Protocol path without new protocol work. Commands
that are not native ready would work only through the HTTP proxy until the proto files are
updated or the command is routed through another domain.

| Group | Commands or endpoints | Native ready | Notes |
|---|---|---|---|
| Charging | `charge_max_range` / `charge_standard` | Not checked | Same shape as the charge limit |
| Charge and precondition schedules | `add_charge_schedule` / `remove_charge_schedule`, `add_precondition_schedule` / `remove_precondition_schedule` | Yes | Needs a list/edit screen. `set_scheduled_charging` and `set_scheduled_departure` are discouraged since firmware 2024.26 |
| Climate comfort | `remote_seat_cooler_request`, `remote_auto_seat_climate_request`, steering wheel heat level, `set_bioweapon_mode`, `set_cop_temp` | Yes | The rest of this group is done |
| Body and access | `actuate_trunk` (front / rear), `flash_lights`, `honk_horn`, `sun_roof_control`, `trigger_homelink`, `remote_start_drive`, `remote_boombox` | Flash, honk, sunroof and HomeLink yes; trunk, remote start and boombox are not in `car_server.proto` | Trunk and remote start likely go through the security-controller (VCSEC) messages; to be confirmed |
| Software | `schedule_software_update`, `cancel_software_update`, `release_notes` | Yes for the two commands | `release_notes` is a plain GET |
| Read-only info | `nearby_charging_sites`, `recent_alerts`, `service_data`, `mobile_enabled`, `fleet_status` | n/a | |
| Charging history | `charging_history`, `charging_invoice` | n/a | `charging_sessions` is for business fleets only |
| Media | `media_toggle_playback`, next / previous track and favourite, `adjust_volume`, volume up / down | Yes | `adjust_volume` needs someone in the car |
| Navigation | `navigation_request`, `navigation_gps_request`, `navigation_sc_request`, `navigation_waypoints_request` | Not in `car_server.proto` | Proxy-only unless the proto is updated |
| Modes and PINs | `set_valet_mode`, `reset_valet_pin`, speed limit mode commands, `set_pin_to_drive`, `guest_mode`, parental controls commands, `set_vehicle_name`, `erase_user_data` | Mostly yes; parental controls not found | PIN entry in a terminal; `erase_user_data` is destructive |
| Sharing and account | `drivers`, share invites, `users/me`, `users/region`, `users/orders` | n/a | |
| Telemetry | `fleet_telemetry_config` create / get / delete, `fleet_telemetry_errors` | n/a | Needs a self-hosted telemetry server; a different project in scope |

### Open questions

- The endpoint pages do not state the OAuth scope each endpoint needs. Vehicle location and
  navigation probably need `vehicle_location`, which the app does not request. Charging
  history may also need a scope the app does not have. Both need checking before those
  groups are planned; adding a scope means users must re-consent.
- Billing categories and rate limits are on Tesla's separate "Billing and Limits" page and
  were not reviewed here. `vehicle_data` is documented as expensive to poll.
- Whether `charge_max_range` / `charge_standard`, trunk and remote start are reachable over
  the native path has not been verified against the proto files.

## Things found in the code that affect the plan

- ~~**Per-command boilerplate.**~~ Done: one command pipeline in `src/command.rs`.
- ~~**`wake_up` retries forever.**~~ Done: it gives up after 90 seconds.
- ~~**Every refresh uses `vehicle_data`.**~~ Done: a refresh never wakes a car, and a car
  that is asleep or offline is read from `vehicle_data_cached`.

## Draft plan

1. **Refactor the command plumbing.** Done. One generic command pipeline (single channel, one
   request / outcome type) so each later command is a few lines. Touches every existing
   command, so it goes in its own PR with no behaviour change.
2. **Cheaper, safer reads.** Done. Refresh and `lazytesla status` read sleeping cars from
   `vehicle_data_cached` and never wake them, and the `wake_up` loop has a timeout. Online
   cars are still read live: Tesla's cache was seen 90 minutes behind a charging car.
3. **Charging extras.** Done. Charging amps, charge port open / close, and amps, charger power and
   time-to-full in the details pane.
4. **Climate comfort.** Done, except seat cooling, auto seat climate, bioweapon mode and
   the overheat-protection temperature. Seat and steering wheel heat, climate keeper mode, max
   preconditioning, cabin overheat protection.
5. **Body and access.** Frunk / trunk, flash, honk, then HomeLink and remote start.
6. **Schedules and software updates.** These need new screens, so they follow the simple
   toggles.
7. **Later or skip.** Charging history, alerts, media, navigation, PIN modes, sharing,
   telemetry.

Sentry Mode landed as its own PR, along with headless `status`, `run` and `wake` commands
for the desktop widget.

## Decisions needed

- Which groups are wanted. Suggested: steps 1–5, with step 6 optional.
- Whether the refactor in step 1 goes ahead before new features. Suggested: yes.
- Whether location-based features (nearby chargers, navigation) are wanted, given the extra
  scope and re-consent.
