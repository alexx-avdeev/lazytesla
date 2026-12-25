use lazytesla::api::{FleetApi, FleetClient};
use lazytesla::auth::partner::PartnerAuth;
use lazytesla::config::Config;
use reqwest::Client;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn test_config(base_url: &str, domain: Option<&str>) -> Config {
    Config {
        client_id: "test-client".into(),
        client_secret: "test-secret".into(),
        redirect_uri: "http://localhost:8484/callback".into(),
        audience: base_url.into(),
        callback_port: 8484,
        domain: domain.map(str::to_string),
        command_proxy_url: None,
        command_proxy_ca_cert: None,
        fleet_key_path: None,
    }
}

fn mock_fleet_api(mock: &MockServer) -> FleetApi {
    let base = mock.uri();
    let config = test_config(&base, Some("example.com"));
    FleetApi::with_clients(
        FleetClient::with_http(base.clone(), Client::new()),
        FleetClient::with_http(base.clone(), Client::new()),
        PartnerAuth::with_options(
            config,
            Client::new(),
            format!("{base}/oauth2/v3/token"),
        ),
    )
}

fn vehicle_data_response() -> serde_json::Value {
    serde_json::json!({
        "response": {
            "vin": "5YJSA11111111111",
            "state": "online",
            "vehicle_state": {
                "vehicle_name": "Nikola 2.0",
                "odometer": 12345.0,
                "locked": true,
                "car_version": "2024.8.9"
            },
            "charge_state": {
                "battery_level": 80,
                "charging_state": "Complete",
                "battery_range": 250.0,
                "charge_limit_soc": 90
            },
            "climate_state": {
                "inside_temp": 22.0,
                "outside_temp": 0.0,
                "is_climate_on": false
            },
            "gui_settings": {
                "gui_temperature_units": "F"
            }
        }
    })
}

fn vehicles_response() -> serde_json::Value {
    serde_json::json!({
        "response": [{
            "id_s": "12345678901234567",
            "vin": "5YJSA11111111111",
            "display_name": "Nikola 2.0",
            "state": "online",
            "in_service": false
        }],
        "count": 1
    })
}

async fn mock_partner_token(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/oauth2/v3/token"))
        .and(body_string_contains("grant_type=client_credentials"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "partner-token",
            "token_type": "Bearer",
            "expires_in": 3600
        })))
        .mount(server)
        .await;
}

#[tokio::test]
async fn list_vehicles_returns_parsed_vehicles() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .and(header("Authorization", "Bearer user-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicles_response()))
        .mount(&server)
        .await;

    let client = FleetClient::with_http(server.uri(), Client::new());
    let vehicles = client
        .list_vehicles("user-token")
        .await
        .expect("vehicle list should succeed");

    assert_eq!(vehicles.len(), 1);
    assert_eq!(vehicles[0].display_name, "Nikola 2.0");
    assert_eq!(vehicles[0].vin, "5YJSA11111111111");
    assert_eq!(vehicles[0].state, "online");
}

#[tokio::test]
async fn register_partner_posts_domain() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/1/partner_accounts"))
        .and(header("Authorization", "Bearer partner-token"))
        .and(body_string_contains("example.com"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "account_id": "registered" }
        })))
        .mount(&server)
        .await;

    let client = FleetClient::with_http(server.uri(), Client::new());
    client
        .register_partner("partner-token", "example.com")
        .await
        .expect("partner registration should succeed");
}

#[tokio::test]
async fn partner_token_uses_client_credentials() {
    let server = MockServer::start().await;
    mock_partner_token(&server).await;

    let config = test_config(&server.uri(), Some("example.com"));
    let partner = PartnerAuth::with_options(
        config,
        Client::new(),
        format!("{}/oauth2/v3/token", server.uri()),
    );

    let token = partner
        .partner_token()
        .await
        .expect("partner token request should succeed");

    assert_eq!(token, "partner-token");
}

#[tokio::test]
async fn fetch_vehicles_registers_then_lists() {
    let server = MockServer::start().await;
    mock_partner_token(&server).await;

    Mock::given(method("POST"))
        .and(path("/api/1/partner_accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "account_id": "registered" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicles_response()))
        .mount(&server)
        .await;

    let api = mock_fleet_api(&server);
    let config = test_config(&server.uri(), Some("example.com"));

    let vehicles = api
        .fetch_vehicles(&config, "user-token")
        .await
        .expect("fetch should register and list vehicles");

    assert_eq!(vehicles.len(), 1);
    assert_eq!(vehicles[0].display_name, "Nikola 2.0");
}

#[tokio::test]
async fn fetch_vehicles_returns_config_error_without_domain() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(ResponseTemplate::new(412).set_body_json(serde_json::json!({
            "error": "account_not_registered",
            "error_description": "Account must be registered in the current region"
        })))
        .mount(&server)
        .await;

    let config = test_config(&server.uri(), None);
    let api = FleetApi::from_config(&config).expect("config should be valid");

    let err = api
        .fetch_vehicles(&config, "user-token")
        .await
        .expect_err("missing domain should return config error");

    assert!(err.to_string().contains("TESLA_DOMAIN"));
}

#[tokio::test]
async fn get_vehicle_data_parses_vehicle_state_name() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles/5YJSA11111111111/vehicle_data"))
        .and(header("Authorization", "Bearer user-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicle_data_response()))
        .mount(&server)
        .await;

    let client = FleetClient::with_http(server.uri(), Client::new());
    let details = client
        .get_vehicle_data("5YJSA11111111111", "user-token")
        .await
        .expect("vehicle data should succeed");

    assert_eq!(details.display_name, "Nikola 2.0");
    assert_eq!(details.battery_level, Some(80));
    assert_eq!(details.odometer, Some(12345.0));
    assert!((details.inside_temp.unwrap() - 71.6).abs() < 0.01);
    assert_eq!(details.display_temperature_unit(), "F");
}

#[tokio::test]
async fn refresh_reads_a_sleeping_car_from_teslas_cache_without_touching_it() {
    let server = MockServer::start().await;
    mock_partner_token(&server).await;

    Mock::given(method("POST"))
        .and(path("/api/1/partner_accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "account_id": "registered" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": [{
                "id_s": "1",
                "vin": "5YJSA11111111111",
                "display_name": "Cherry",
                "state": "asleep",
                "in_service": false
            }],
            "count": 1
        })))
        .mount(&server)
        .await;

    // A live read or a wake-up would be a bug: neither may be requested.
    Mock::given(method("GET"))
        .and(path("/api/1/vehicles/5YJSA11111111111/vehicle_data"))
        .respond_with(ResponseTemplate::new(408))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/1/vehicles/5YJSA11111111111/wake_up"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles/5YJSA11111111111/vehicle_data_cached"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": {
                "charge_state": { "battery_level": 64, "timestamp": 1_797_800_000_000_i64 },
                "vehicle_state": { "locked": true, "sentry_mode": true },
                "gui_settings": { "gui_temperature_units": "F" }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let api = mock_fleet_api(&server);
    let config = test_config(&server.uri(), Some("example.com"));

    let refresh = api
        .refresh_vehicles(&config, "user-token")
        .await
        .expect("refresh should use cached data");

    let details = refresh.details.get("5YJSA11111111111").expect("cached details");
    assert!(details.cached);
    assert_eq!(details.display_name, "Cherry");
    assert_eq!(details.state, "asleep");
    assert_eq!(details.battery_level, Some(64));
    assert_eq!(details.sentry_mode, Some(true));
    assert_eq!(details.fetched_at.timestamp_millis(), 1_797_800_000_000);
}

#[tokio::test]
async fn refresh_vehicles_fetches_details_for_each_vehicle() {
    let server = MockServer::start().await;
    mock_partner_token(&server).await;

    Mock::given(method("POST"))
        .and(path("/api/1/partner_accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "account_id": "registered" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicles_response()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles/5YJSA11111111111/vehicle_data"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicle_data_response()))
        .mount(&server)
        .await;

    let api = mock_fleet_api(&server);
    let config = test_config(&server.uri(), Some("example.com"));

    let refresh = api
        .refresh_vehicles(&config, "user-token")
        .await
        .expect("refresh should list vehicles and fetch details");

    assert_eq!(refresh.vehicles.len(), 1);
    assert_eq!(refresh.details.len(), 1);
    assert_eq!(
        refresh.details.get("5YJSA11111111111").unwrap().display_name,
        "Nikola 2.0"
    );
}

#[tokio::test]
async fn auto_conditioning_start_sends_command() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/1/vehicles/5YJSA11111111111/command/auto_conditioning_start"))
        .and(header("Authorization", "Bearer user-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "result": true, "reason": "" }
        })))
        .mount(&server)
        .await;

    let mut api = mock_fleet_api(&server);

    api.send_climate_command(
        "5YJSA11111111111",
        lazytesla::api::ClimateAction::Start,
        "user-token",
    )
    .await
    .expect("climate start should succeed");
}

#[tokio::test]
async fn door_lock_sends_command() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/1/vehicles/5YJSA11111111111/command/door_lock"))
        .and(header("Authorization", "Bearer user-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "result": true, "reason": "" }
        })))
        .mount(&server)
        .await;

    let mut api = mock_fleet_api(&server);

    api.send_lock_command(
        "5YJSA11111111111",
        lazytesla::api::LockAction::Lock,
        "user-token",
    )
    .await
    .expect("door lock should succeed");
}

#[tokio::test]
async fn door_unlock_sends_command() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/1/vehicles/5YJSA11111111111/command/door_unlock"))
        .and(header("Authorization", "Bearer user-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "result": true, "reason": "" }
        })))
        .mount(&server)
        .await;

    let mut api = mock_fleet_api(&server);

    api.send_lock_command(
        "5YJSA11111111111",
        lazytesla::api::LockAction::Unlock,
        "user-token",
    )
    .await
    .expect("door unlock should succeed");
}

#[tokio::test]
async fn auto_conditioning_stop_sends_command() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/1/vehicles/5YJSA11111111111/command/auto_conditioning_stop"))
        .and(header("Authorization", "Bearer user-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "result": true, "reason": "" }
        })))
        .mount(&server)
        .await;

    let mut api = mock_fleet_api(&server);

    api.send_climate_command(
        "5YJSA11111111111",
        lazytesla::api::ClimateAction::Stop,
        "user-token",
    )
    .await
    .expect("climate stop should succeed");
}

#[tokio::test]
async fn vehicle_command_returns_api_error_when_rejected() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/1/vehicles/5YJSA11111111111/command/auto_conditioning_start"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "result": false, "reason": "vehicle unavailable" }
        })))
        .mount(&server)
        .await;

    let client = FleetClient::with_http(server.uri(), Client::new());
    let err = client
        .send_command(
            "5YJSA11111111111",
            "auto_conditioning_start",
            "user-token",
            true,
        )
        .await
        .expect_err("rejected command should fail");

    assert!(err.to_string().contains("vehicle unavailable"));
}

#[tokio::test]
async fn refresh_vehicles_keeps_partial_details_when_one_fetch_fails() {
    let server = MockServer::start().await;
    mock_partner_token(&server).await;

    Mock::given(method("POST"))
        .and(path("/api/1/partner_accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "account_id": "registered" }
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": [
                {
                    "id_s": "1",
                    "vin": "5YJSA11111111111",
                    "display_name": "Car 1",
                    "state": "online",
                    "in_service": false
                },
                {
                    "id_s": "2",
                    "vin": "5YJSA22222222222",
                    "display_name": "Car 2",
                    "state": "asleep",
                    "in_service": false
                }
            ]
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles/5YJSA11111111111/vehicle_data"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicle_data_response()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles/5YJSA22222222222/vehicle_data"))
        .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
            "error": "vehicle unavailable"
        })))
        .mount(&server)
        .await;

    let api = mock_fleet_api(&server);
    let config = test_config(&server.uri(), Some("example.com"));

    let refresh = api
        .refresh_vehicles(&config, "user-token")
        .await
        .expect("refresh should succeed with partial details");

    assert_eq!(refresh.vehicles.len(), 2);
    assert_eq!(refresh.details.len(), 1);
    assert!(refresh.details.contains_key("5YJSA11111111111"));
}

#[tokio::test]
async fn fetch_vehicles_retries_list_after_registration_error() {
    let server = MockServer::start().await;
    mock_partner_token(&server).await;

    Mock::given(method("POST"))
        .and(path("/api/1/partner_accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "response": { "account_id": "registered" }
        })))
        .expect(2)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(
            ResponseTemplate::new(412).set_body_json(serde_json::json!({
                "error": "account_not_registered",
                "error_description": "Account must be registered in the current region"
            })),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/1/vehicles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vehicles_response()))
        .mount(&server)
        .await;

    let api = mock_fleet_api(&server);
    let config = test_config(&server.uri(), Some("example.com"));

    let vehicles = api
        .fetch_vehicles(&config, "user-token")
        .await
        .expect("fetch should retry after registration error");

    assert_eq!(vehicles.len(), 1);
}
const VIN: &str = "5YJSA11111111111";

fn fast_resume_api(server: &MockServer) -> FleetApi {
    mock_fleet_api(server).with_charge_resume_timing(lazytesla::api::ChargeResumeTiming {
        poll_interval: std::time::Duration::ZERO,
        poll_attempts: 2,
        restore_attempts: 3,
        restore_retry_delay: std::time::Duration::ZERO,
    })
}

fn charge_state_response(state: &str, battery_level: u8, limit: u8) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "response": {
            "vin": VIN,
            "state": "online",
            "charge_state": {
                "battery_level": battery_level,
                "charging_state": state,
                "charge_limit_soc": limit
            }
        }
    }))
}

fn command_result(result: bool, reason: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(serde_json::json!({
        "response": { "result": result, "reason": reason }
    }))
}

async fn mount_command(server: &MockServer, command: &str, response: ResponseTemplate, times: u64) {
    Mock::given(method("POST"))
        .and(path(format!("/api/1/vehicles/{VIN}/command/{command}")))
        .respond_with(response)
        .up_to_n_times(times)
        .mount(server)
        .await;
}

async fn mount_vehicle_data(server: &MockServer, response: ResponseTemplate, times: u64) {
    Mock::given(method("GET"))
        .and(path(format!("/api/1/vehicles/{VIN}/vehicle_data")))
        .respond_with(response)
        .up_to_n_times(times)
        .mount(server)
        .await;
}

/// Requests in arrival order, as `vehicle_data` or `<command>[ <body>]`.
async fn request_log(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .expect("request recording enabled")
        .iter()
        .map(|request| {
            let name = request.url.path().rsplit('/').next().unwrap_or("").to_string();
            let body = String::from_utf8_lossy(&request.body);
            if body.is_empty() || body == "{}" {
                name
            } else {
                format!("{name} {body}")
            }
        })
        .collect()
}

async fn start_charging(api: &mut FleetApi) -> lazytesla::api::ChargeCommandReport {
    api.send_charge_command(
        VIN,
        lazytesla::api::ChargeAction::Start,
        "user-token",
        &|_status| {},
    )
    .await
}

#[tokio::test]
async fn set_charging_amps_posts_the_requested_current() {
    let server = MockServer::start().await;
    mount_command(&server, "set_charging_amps", command_result(true, ""), 1).await;

    mock_fleet_api(&server)
        .send_charging_amps_command(VIN, 16, "user-token")
        .await
        .expect("amps accepted");

    assert_eq!(
        request_log(&server).await,
        vec![r#"set_charging_amps {"charging_amps":16}"#]
    );
}

#[tokio::test]
async fn comfort_commands_post_their_bodies() {
    use lazytesla::api::{ClimateKeeperMode, ComfortAction, OverheatProtection, Seat};

    let server = MockServer::start().await;
    for command in [
        "remote_seat_heater_request",
        "remote_steering_wheel_heater_request",
        "set_preconditioning_max",
        "set_climate_keeper_mode",
        "set_cabin_overheat_protection",
    ] {
        mount_command(&server, command, command_result(true, ""), 1).await;
    }

    let mut api = mock_fleet_api(&server);
    for action in [
        ComfortAction::SeatHeat { seat: Seat::RearCenter, level: 3 },
        ComfortAction::SteeringWheelHeat(true),
        ComfortAction::MaxDefrost(true),
        ComfortAction::Keeper(ClimateKeeperMode::Camp),
        ComfortAction::OverheatProtection(OverheatProtection::Off),
    ] {
        api.send_comfort_command(VIN, action, "user-token")
            .await
            .expect("comfort command accepted");
    }

    assert_eq!(
        request_log(&server).await,
        vec![
            r#"remote_seat_heater_request {"level":3,"seat_position":4}"#,
            r#"remote_steering_wheel_heater_request {"on":true}"#,
            r#"set_preconditioning_max {"manual_override":false,"on":true}"#,
            r#"set_climate_keeper_mode {"climate_keeper_mode":3,"manual_override":false}"#,
            r#"set_cabin_overheat_protection {"fan_only":false,"on":false}"#,
        ]
    );
}

#[tokio::test]
async fn charge_port_commands_post_open_and_close() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_port_door_open", command_result(true, ""), 1).await;
    mount_command(&server, "charge_port_door_close", command_result(true, ""), 1).await;

    let mut api = mock_fleet_api(&server);
    api.send_charge_port_command(VIN, lazytesla::api::ChargePortAction::Open, "user-token")
        .await
        .expect("port opened");
    api.send_charge_port_command(VIN, lazytesla::api::ChargePortAction::Close, "user-token")
        .await
        .expect("port closed");

    assert_eq!(
        request_log(&server).await,
        vec!["charge_port_door_open", "charge_port_door_close"]
    );
}

#[tokio::test]
async fn charge_start_succeeds_without_touching_charge_limit() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(true, ""), 1).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    assert_eq!(
        report.result.expect("started"),
        lazytesla::api::ChargeCommandResult::Started
    );
    assert_eq!(report.charge_limit_left_at, None);
    assert_eq!(request_log(&server).await, vec!["charge_start"]);
}

#[tokio::test]
async fn complete_session_is_restarted_by_nudging_live_charge_limit() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(false, "complete"), 1).await;
    mount_command(&server, "set_charge_limit", command_result(true, ""), 2).await;
    // Live limit is 90 (whatever the UI cache says); car starts charging once it is raised.
    mount_vehicle_data(&server, charge_state_response("Complete", 85, 90), 1).await;
    mount_vehicle_data(&server, charge_state_response("Charging", 85, 91), 1).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    assert_eq!(
        report.result.expect("restarted"),
        lazytesla::api::ChargeCommandResult::AlreadyActive(
            lazytesla::api::ChargeAlreadyActive::Charging
        )
    );
    assert_eq!(report.charge_limit_left_at, None);
    assert_eq!(
        request_log(&server).await,
        vec![
            "charge_start",
            "vehicle_data",
            r#"set_charge_limit {"percent":91}"#,
            "vehicle_data",
            r#"set_charge_limit {"percent":90}"#,
        ]
    );
}

#[tokio::test]
async fn complete_session_restart_sends_charge_start_when_car_does_not_start_itself() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(false, "complete"), 1).await;
    mount_command(&server, "charge_start", command_result(true, ""), 1).await;
    mount_command(&server, "set_charge_limit", command_result(true, ""), 2).await;
    mount_vehicle_data(&server, charge_state_response("Complete", 85, 90), 3).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    assert_eq!(
        report.result.expect("started"),
        lazytesla::api::ChargeCommandResult::Started
    );
    assert_eq!(
        request_log(&server).await,
        vec![
            "charge_start",
            "vehicle_data",
            r#"set_charge_limit {"percent":91}"#,
            "vehicle_data",
            "vehicle_data",
            r#"set_charge_limit {"percent":90}"#,
            "charge_start",
        ]
    );
}

#[tokio::test]
async fn complete_session_at_max_limit_nudges_down_then_back() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(false, "complete"), 1).await;
    mount_command(&server, "charge_start", command_result(false, "is_charging"), 1).await;
    mount_command(&server, "set_charge_limit", command_result(true, ""), 2).await;
    mount_vehicle_data(&server, charge_state_response("Complete", 96, 100), 1).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    assert_eq!(
        report.result.expect("restarted"),
        lazytesla::api::ChargeCommandResult::AlreadyActive(
            lazytesla::api::ChargeAlreadyActive::Charging
        )
    );
    assert_eq!(
        request_log(&server).await,
        vec![
            "charge_start",
            "vehicle_data",
            r#"set_charge_limit {"percent":99}"#,
            r#"set_charge_limit {"percent":100}"#,
            "charge_start",
        ]
    );
}

#[tokio::test]
async fn complete_session_at_charge_limit_is_not_nudged() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(false, "complete"), 1).await;
    mount_vehicle_data(&server, charge_state_response("Complete", 90, 90), 1).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    let message = report.result.expect_err("nothing to charge").to_string();
    assert!(message.contains("already at the 90% charge limit"), "{message}");
    assert_eq!(report.charge_limit_left_at, None);
    assert_eq!(request_log(&server).await, vec!["charge_start", "vehicle_data"]);
}

#[tokio::test]
async fn failed_limit_restore_is_retried_then_reported() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(false, "complete"), 1).await;
    mount_command(&server, "set_charge_limit", command_result(true, ""), 1).await;
    mount_command(&server, "set_charge_limit", command_result(false, "timeout"), 3).await;
    mount_vehicle_data(&server, charge_state_response("Complete", 85, 90), 1).await;
    mount_vehicle_data(&server, charge_state_response("Charging", 85, 91), 1).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    let message = report.result.expect_err("restore failed").to_string();
    assert!(message.contains("left at 91%"), "{message}");
    assert_eq!(report.charge_limit_left_at, Some(91));
    let restores = request_log(&server)
        .await
        .iter()
        .filter(|entry| entry.as_str() == r#"set_charge_limit {"percent":90}"#)
        .count();
    assert_eq!(restores, 3);
}

#[tokio::test]
async fn limit_restore_recovers_after_transient_failure() {
    let server = MockServer::start().await;
    mount_command(&server, "charge_start", command_result(false, "complete"), 1).await;
    mount_command(&server, "set_charge_limit", command_result(true, ""), 1).await;
    mount_command(&server, "set_charge_limit", command_result(false, "timeout"), 1).await;
    mount_command(&server, "set_charge_limit", command_result(true, ""), 1).await;
    mount_vehicle_data(&server, charge_state_response("Complete", 85, 90), 1).await;
    mount_vehicle_data(&server, charge_state_response("Charging", 85, 91), 1).await;

    let report = start_charging(&mut fast_resume_api(&server)).await;

    assert!(report.result.is_ok(), "{:?}", report.result);
    assert_eq!(report.charge_limit_left_at, None);
}
