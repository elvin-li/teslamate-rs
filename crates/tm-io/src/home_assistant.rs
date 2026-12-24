use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use tm_core::VehicleSummary;

use crate::mqtt::{MqttConfig, build_topic};

const LEGACY_ENTITIES: &[(&str, &str)] = &[
    ("sensor", "display_name"),
    ("sensor", "state"),
    ("sensor", "charging_state"),
    ("sensor", "since"),
    ("sensor", "version"),
    ("sensor", "update_version"),
    ("sensor", "model"),
    ("sensor", "trim_badging"),
    ("sensor", "exterior_color"),
    ("sensor", "wheel_type"),
    ("sensor", "spoiler_type"),
    ("sensor", "geofence"),
    ("sensor", "shift_state"),
    ("binary_sensor", "park_brake"),
    ("sensor", "power"),
    ("sensor", "speed"),
    ("sensor", "heading"),
    ("sensor", "elevation"),
    ("sensor", "inside_temp"),
    ("sensor", "outside_temp"),
    ("sensor", "odometer"),
    ("sensor", "est_battery_range"),
    ("sensor", "rated_battery_range"),
    ("sensor", "ideal_battery_range"),
    ("sensor", "battery_level"),
    ("sensor", "usable_battery_level"),
    ("sensor", "charge_energy_added"),
    ("sensor", "charge_limit_soc"),
    ("sensor", "charger_actual_current"),
    ("sensor", "charger_phases"),
    ("sensor", "charger_power"),
    ("sensor", "charger_voltage"),
    ("sensor", "scheduled_charging_start_time"),
    ("sensor", "time_to_full_charge"),
    ("sensor", "tpms_pressure_fl"),
    ("sensor", "tpms_pressure_fr"),
    ("sensor", "tpms_pressure_rl"),
    ("sensor", "tpms_pressure_rr"),
    ("sensor", "active_route_destination"),
    ("sensor", "active_route_energy_at_arrival"),
    ("sensor", "active_route_distance_to_arrival"),
    ("sensor", "active_route_minutes_to_arrival"),
    ("sensor", "active_route_traffic_minutes_delay"),
    ("device_tracker", "location"),
    ("device_tracker", "active_route_location"),
    ("binary_sensor", "healthy"),
    ("binary_sensor", "sentry_mode"),
    ("binary_sensor", "windows_open"),
    ("binary_sensor", "doors_open"),
    ("binary_sensor", "trunk_open"),
    ("binary_sensor", "frunk_open"),
    ("binary_sensor", "is_user_present"),
    ("binary_sensor", "is_climate_on"),
    ("binary_sensor", "is_preconditioning"),
    ("binary_sensor", "plugged_in"),
    ("binary_sensor", "charge_port_door_open"),
    ("binary_sensor", "locked"),
    ("binary_sensor", "update_available"),
    ("sensor", "tpms_pressure_fl_psi"),
    ("sensor", "tpms_pressure_fr_psi"),
    ("sensor", "tpms_pressure_rl_psi"),
    ("sensor", "tpms_pressure_rr_psi"),
];

fn discovery_prefix(cfg: &MqttConfig) -> &str {
    let p = cfg.discovery_prefix.trim();
    if p.is_empty() { "homeassistant" } else { p }
}

fn clean_namespace(cfg: &MqttConfig) -> Option<&str> {
    cfg.namespace
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn sanitize_id_segment(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_matches('_')
        .to_owned()
}

fn node_id(cfg: &MqttConfig, car_id: i16) -> String {
    match clean_namespace(cfg).map(sanitize_id_segment).filter(|s| !s.is_empty()) {
        Some(ns) => format!("teslamate_{ns}_{car_id}"),
        None => format!("teslamate_{car_id}"),
    }
}

fn device_identifier(cfg: &MqttConfig, car_id: i16) -> String {
    match clean_namespace(cfg).map(sanitize_id_segment).filter(|s| !s.is_empty()) {
        Some(ns) => format!("teslamate_{ns}_car_{car_id}"),
        None => format!("teslamate_car_{car_id}"),
    }
}

/// Returns all 62 legacy single-component Home Assistant discovery cleanup
/// topics matching `@legacy_discovery_entities` in upstream `home_assistant.ex`.
pub fn legacy_discovery_topics(cfg: &MqttConfig, car_id: i16) -> Vec<String> {
    let prefix = discovery_prefix(cfg);
    let node = node_id(cfg, car_id);
    LEGACY_ENTITIES
        .iter()
        .map(|(component, object_id)| format!("{prefix}/{component}/{node}/{object_id}/config"))
        .collect()
}

/// Builds the Home Assistant MQTT Device Discovery topic and JSON payload
/// (`dev`, `o`, `availability`, `cmps`) for the given vehicle summary.
pub fn build_device_discovery_message(cfg: &MqttConfig, summary: &VehicleSummary) -> (String, String) {
    let prefix = discovery_prefix(cfg);
    let node = node_id(cfg, summary.car_id);
    let ns = clean_namespace(cfg);
    let topic = format!("{prefix}/device/{node}/config");

    let dev = build_device(cfg, summary);
    let origin = json!({
        "name": "TeslaMate",
        "sw": env!("CARGO_PKG_VERSION"),
        "url": "https://docs.teslamate.org/"
    });
    let availability = json!([{
        "topic": build_topic(ns, summary.car_id, "state"),
        "value_template": "{{ 'online' if value | length > 0 else 'offline' }}"
    }]);

    let cmps = build_components(cfg, ns, summary.car_id, &node);

    let payload = json!({
        "dev": dev,
        "o": origin,
        "availability": availability,
        "cmps": cmps
    })
    .to_string();

    (topic, payload)
}

fn build_device(cfg: &MqttConfig, summary: &VehicleSummary) -> Value {
    let name = summary
        .display_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("Tesla #{}", summary.car_id));
    let model = model_name(summary).unwrap_or_else(|| "Tesla".to_owned());

    let mut dev = Map::new();
    dev.insert(
        "ids".to_owned(),
        json!([device_identifier(cfg, summary.car_id)]),
    );
    dev.insert("mf".to_owned(), json!("Tesla"));
    dev.insert("name".to_owned(), json!(name));
    dev.insert("mdl".to_owned(), json!(model));
    if let Some(ref ver) = summary.version
        && !ver.is_empty()
    {
        dev.insert("sw".to_owned(), json!(ver));
    }
    if !summary.vin.is_empty() {
        dev.insert("sn".to_owned(), json!(summary.vin));
    }
    Value::Object(dev)
}

fn format_model(model: &str) -> String {
    if matches!(model, "S" | "X" | "3" | "Y") {
        format!("Model {model}")
    } else {
        model.to_owned()
    }
}

fn split_camel_case(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 4);
    let mut prev_lower = false;
    for ch in value.chars() {
        if prev_lower && ch.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(ch);
        prev_lower = ch.is_ascii_lowercase();
    }
    out
}

fn format_wheel_type(wheel_type: &str) -> String {
    let bytes = wheel_type.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    let name_end = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let size_end = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if name_end > 0 && size_end > name_end && i == bytes.len() {
        let name = split_camel_case(&wheel_type[..name_end]);
        let size = format!("{}\"", &wheel_type[name_end..size_end]);
        let suffix = split_camel_case(&wheel_type[size_end..]);
        let parts: Vec<String> = [name, size, suffix]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        parts.join(" ")
    } else {
        split_camel_case(wheel_type)
    }
}

fn format_spoiler_type(spoiler_type: Option<&str>) -> Option<String> {
    let s = spoiler_type.map(str::trim).filter(|s| !s.is_empty())?;
    if s.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(split_camel_case(s))
    }
}

fn model_name(summary: &VehicleSummary) -> Option<String> {
    let raw_model = summary.model.as_deref().filter(|s| !s.is_empty())?;
    let mut model_parts = vec![format_model(raw_model)];
    if let Some(trim) = summary.trim_badging.as_deref().filter(|s| !s.is_empty()) {
        model_parts.push(trim.to_owned());
    }
    let base = model_parts.join(" ");

    let mut details = Vec::new();
    if let Some(color) = summary.exterior_color.as_deref().filter(|s| !s.is_empty()) {
        details.push(split_camel_case(color));
    }
    if let Some(wheels) = summary.wheel_type.as_deref().filter(|s| !s.is_empty()) {
        details.push(format!("{} Wheels", format_wheel_type(wheels)));
    }
    if let Some(spoiler) = format_spoiler_type(summary.spoiler_type.as_deref()) {
        details.push(format!("{spoiler} Spoiler"));
    }

    if details.is_empty() {
        Some(base)
    } else {
        Some(format!("{base} ({})", details.join(", ")))
    }
}

struct ComponentBuilder {
    node: String,
    ns: Option<String>,
    car_id: i16,
    cmps: BTreeMap<String, Value>,
}

impl ComponentBuilder {
    fn new(node: &str, ns: Option<&str>, car_id: i16) -> Self {
        Self {
            node: node.to_owned(),
            ns: ns.map(ToOwned::to_owned),
            car_id,
            cmps: BTreeMap::new(),
        }
    }

    fn topic(&self, key: &str) -> String {
        build_topic(self.ns.as_deref(), self.car_id, key)
    }

    fn insert(&mut self, component_id: &str, platform: &str, mut props: Map<String, Value>) {
        props.insert("p".to_owned(), json!(platform));
        props.insert(
            "unique_id".to_owned(),
            json!(format!("{}_{}", self.node, component_id)),
        );
        self.cmps
            .insert(component_id.to_owned(), Value::Object(props));
    }

    fn sensor(&mut self, component_id: &str, state_key: &str, name: &str, extra: Value) {
        let mut map = extra.as_object().cloned().unwrap_or_default();
        map.insert("state_topic".to_owned(), json!(self.topic(state_key)));
        map.insert("name".to_owned(), json!(name));
        self.insert(component_id, "sensor", map);
    }

    fn binary_true_false(
        &mut self,
        component_id: &str,
        state_key: &str,
        name: &str,
        extra: Value,
    ) {
        let mut map = extra.as_object().cloned().unwrap_or_default();
        map.insert("state_topic".to_owned(), json!(self.topic(state_key)));
        map.insert("name".to_owned(), json!(name));
        map.insert("payload_on".to_owned(), json!("true"));
        map.insert("payload_off".to_owned(), json!("false"));
        self.insert(component_id, "binary_sensor", map);
    }
}

fn active_route_availability(topic: &str) -> Value {
    json!({
        "topic": topic,
        "value_template": "{{ 'online' if value_json is mapping and not value_json.get('error') else 'offline' }}"
    })
}

fn active_route_value_template(key: &str) -> String {
    format!(
        "{{% if value_json is mapping and not value_json.get('error') and value_json.get('{key}') is not none %}}{{{{ value_json.get('{key}') }}}}{{% endif %}}"
    )
}

fn build_components(
    cfg: &MqttConfig,
    ns: Option<&str>,
    car_id: i16,
    node: &str,
) -> BTreeMap<String, Value> {
    let mut b = ComponentBuilder::new(node, ns, car_id);

    let is_imperial = cfg.unit_of_length.trim().eq_ignore_ascii_case("mi");
    let is_fahrenheit = cfg.unit_of_temperature.trim().eq_ignore_ascii_case("F")
        || cfg.unit_of_temperature.trim().eq_ignore_ascii_case("°F");
    let is_psi = cfg.unit_of_pressure.trim().eq_ignore_ascii_case("psi");

    let (dist_unit, dist_template) = if is_imperial {
        ("mi", Some("{{ (value | float * 0.621371) | round(0) }}"))
    } else {
        ("km", None)
    };
    let (speed_unit, speed_template) = if is_imperial {
        ("mph", Some("{{ (value | float * 0.621371) | round(0) }}"))
    } else {
        ("km/h", None)
    };
    let (elev_unit, elev_template) = if is_imperial {
        ("ft", Some("{{ (value | float * 3.28084) | round(0) }}"))
    } else {
        ("m", None)
    };
    let (temp_unit, temp_template) = if is_fahrenheit {
        ("°F", Some("{{ (value | float * 9 / 5 + 32) | round(1) }}"))
    } else {
        ("°C", None)
    };
    let (press_unit, press_template) = if is_psi {
        ("psi", Some("{{ (value | float * 14.5038) | round(1) }}"))
    } else {
        ("bar", None)
    };

    // --- Generic sensors (string/raw values) ---
    b.sensor(
        "display_name",
        "display_name",
        "Display Name",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:form-textbox"
        }),
    );
    b.sensor(
        "latitude",
        "latitude",
        "Latitude",
        json!({
            "enabled_by_default": false,
            "state_class": "measurement",
            "unit_of_measurement": "°",
            "icon": "mdi:latitude"
        }),
    );
    b.sensor(
        "raw_location",
        "location",
        "Location",
        json!({
            "enabled_by_default": false,
            "icon": "mdi:car"
        }),
    );
    b.sensor(
        "longitude",
        "longitude",
        "Longitude",
        json!({
            "enabled_by_default": false,
            "state_class": "measurement",
            "unit_of_measurement": "°",
            "icon": "mdi:longitude"
        }),
    );
    b.sensor(
        "state",
        "state",
        "State",
        json!({
            "icon": "mdi:car-connected",
            "value_template": "{{ value | title }}"
        }),
    );
    b.sensor(
        "charging_state",
        "charging_state",
        "Charging State",
        json!({
            "icon": "mdi:ev-station",
            "value_template": "{{ value | regex_replace('(?<=[a-z])(?=[A-Z])', ' ') }}"
        }),
    );
    b.binary_true_false(
        "charging",
        "charging_state",
        "Charging",
        json!({
            "device_class": "battery_charging",
            "value_template": "{{ 'true' if value == 'Charging' else 'false' }}",
            "icon": "mdi:battery-charging"
        }),
    );
    b.sensor(
        "climate_keeper_mode",
        "climate_keeper_mode",
        "Climate Keeper",
        json!({
            "icon": "mdi:air-conditioner",
            "value_template": "{{ value | title }}"
        }),
    );
    b.sensor(
        "center_display_state",
        "center_display_state",
        "Center Display",
        json!({
            "icon": "mdi:television",
            "value_template": "{% set states = {0: 'off', 2: 'standby', 3: 'charging', 4: 'on', 5: 'large_charging', 6: 'ready_to_unlock', 7: 'sentry_mode', 8: 'dog_mode', 9: 'media'} %}{% set state = states.get(value | int(-1)) %}{% if state %}{{ state }}{% endif %}"
        }),
    );
    b.sensor(
        "since",
        "since",
        "Last Seen",
        json!({
            "device_class": "timestamp",
            "icon": "mdi:timer-sand"
        }),
    );
    b.sensor(
        "version",
        "version",
        "Version",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:numeric"
        }),
    );
    b.binary_true_false(
        "update_available",
        "update_available",
        "Update Available",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false
        }),
    );
    b.sensor(
        "update_version",
        "update_version",
        "Update Version",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:numeric"
        }),
    );
    b.sensor(
        "model",
        "model",
        "Model",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:form-textbox"
        }),
    );
    b.sensor(
        "trim_badging",
        "trim_badging",
        "Trim Badging",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:shield-star-outline"
        }),
    );
    b.sensor(
        "exterior_color",
        "exterior_color",
        "Exterior Color",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:palette",
            "value_template": "{{ value | regex_replace('(?<=[a-z])(?=[A-Z])', ' ') }}"
        }),
    );
    b.sensor(
        "wheel_type",
        "wheel_type",
        "Wheel Type",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:tire"
        }),
    );
    b.sensor(
        "spoiler_type",
        "spoiler_type",
        "Spoiler Type",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:car-sports"
        }),
    );
    b.sensor(
        "geofence",
        "geofence",
        "Geofence",
        json!({ "icon": "mdi:earth" }),
    );
    b.sensor(
        "shift_state",
        "shift_state",
        "Shift State",
        json!({ "icon": "mdi:car-shift-pattern" }),
    );

    // Park brake
    {
        let mut m = Map::new();
        m.insert("state_topic".to_owned(), json!(b.topic("shift_state")));
        m.insert("name".to_owned(), json!("Parking Brake"));
        m.insert(
            "value_template".to_owned(),
            json!("{% if value in ['', 'P'] %}ON{% elif value in ['D', 'N', 'R'] %}OFF{% else %}{{ none }}{% endif %}"),
        );
        m.insert("icon".to_owned(), json!("mdi:car-brake-parking"));
        b.insert("park_brake", "binary_sensor", m);
    }

    // --- Numeric sensors ---
    b.sensor(
        "power",
        "power",
        "Power",
        json!({
            "device_class": "power",
            "state_class": "measurement",
            "unit_of_measurement": "kW",
            "suggested_display_precision": 0
        }),
    );

    {
        let mut props = json!({
            "device_class": "speed",
            "state_class": "measurement",
            "unit_of_measurement": speed_unit,
            "suggested_display_precision": 0,
            "icon": "mdi:speedometer"
        });
        if let Some(tpl) = speed_template {
            props["value_template"] = json!(tpl);
        }
        b.sensor("speed", "speed", "Speed", props);
    }

    b.sensor(
        "heading",
        "heading",
        "Heading",
        json!({
            "state_class": "measurement_angle",
            "unit_of_measurement": "°",
            "suggested_display_precision": 0,
            "icon": "mdi:compass"
        }),
    );

    {
        let mut props = json!({
            "device_class": "distance",
            "state_class": "measurement",
            "unit_of_measurement": elev_unit,
            "suggested_display_precision": 0,
            "icon": "mdi:image-filter-hdr"
        });
        if let Some(tpl) = elev_template {
            props["value_template"] = json!(tpl);
        }
        b.sensor("elevation", "elevation", "Elevation", props);
    }

    for (id, key, name) in [
        ("inside_temp", "inside_temp", "Temperature (Inside)"),
        ("outside_temp", "outside_temp", "Temperature (Outside)"),
    ] {
        let mut props = json!({
            "device_class": "temperature",
            "state_class": "measurement",
            "unit_of_measurement": temp_unit,
            "suggested_display_precision": 1,
            "icon": "mdi:thermometer-lines"
        });
        if let Some(tpl) = temp_template {
            props["value_template"] = json!(tpl);
        }
        b.sensor(id, key, name, props);
    }

    {
        let mut props = json!({
            "device_class": "distance",
            "state_class": "total_increasing",
            "unit_of_measurement": dist_unit,
            "suggested_display_precision": 0,
            "icon": "mdi:counter"
        });
        if let Some(tpl) = dist_template {
            props["value_template"] = json!(tpl);
        }
        b.sensor("odometer", "odometer", "Odometer", props);
    }

    for (id, key, name) in [
        ("est_battery_range", "est_battery_range_km", "Range (Estimated)"),
        ("rated_battery_range", "rated_battery_range_km", "Range (Rated)"),
        ("ideal_battery_range", "ideal_battery_range_km", "Range (Ideal)"),
    ] {
        let mut props = json!({
            "device_class": "distance",
            "state_class": "measurement",
            "unit_of_measurement": dist_unit,
            "suggested_display_precision": 0,
            "icon": "mdi:map-marker-distance"
        });
        if let Some(tpl) = dist_template {
            props["value_template"] = json!(tpl);
        }
        b.sensor(id, key, name, props);
    }

    b.sensor(
        "battery_level",
        "battery_level",
        "Battery",
        json!({
            "device_class": "battery",
            "state_class": "measurement",
            "unit_of_measurement": "%"
        }),
    );
    b.sensor(
        "usable_battery_level",
        "usable_battery_level",
        "Usable Battery",
        json!({
            "device_class": "battery",
            "state_class": "measurement",
            "unit_of_measurement": "%"
        }),
    );
    b.sensor(
        "charge_energy_added",
        "charge_energy_added",
        "Energy Added",
        json!({
            "device_class": "energy",
            "state_class": "total_increasing",
            "unit_of_measurement": "kWh",
            "suggested_display_precision": 1,
            "icon": "mdi:battery-charging"
        }),
    );
    b.sensor(
        "charge_limit_soc",
        "charge_limit_soc",
        "Charge Limit",
        json!({
            "state_class": "measurement",
            "unit_of_measurement": "%",
            "suggested_display_precision": 0,
            "icon": "mdi:battery-charging-90"
        }),
    );
    b.sensor(
        "charger_actual_current",
        "charger_actual_current",
        "Charger Current",
        json!({
            "device_class": "current",
            "state_class": "measurement",
            "unit_of_measurement": "A",
            "suggested_display_precision": 0
        }),
    );
    b.sensor(
        "charge_current_request",
        "charge_current_request",
        "Charge Current Request",
        json!({
            "device_class": "current",
            "state_class": "measurement",
            "unit_of_measurement": "A",
            "suggested_display_precision": 0
        }),
    );
    b.sensor(
        "charge_current_request_max",
        "charge_current_request_max",
        "Charge Current Request (Max)",
        json!({
            "device_class": "current",
            "state_class": "measurement",
            "unit_of_measurement": "A",
            "suggested_display_precision": 0
        }),
    );
    b.sensor(
        "charger_phases",
        "charger_phases",
        "Charger Phases",
        json!({
            "state_class": "measurement",
            "unit_of_measurement": "phases",
            "suggested_display_precision": 0,
            "icon": "mdi:sine-wave"
        }),
    );
    b.sensor(
        "charger_power",
        "charger_power",
        "Charger Power",
        json!({
            "device_class": "power",
            "state_class": "measurement",
            "unit_of_measurement": "kW",
            "suggested_display_precision": 0
        }),
    );
    b.sensor(
        "charger_voltage",
        "charger_voltage",
        "Charger Voltage",
        json!({
            "device_class": "voltage",
            "state_class": "measurement",
            "unit_of_measurement": "V",
            "suggested_display_precision": 0
        }),
    );
    b.sensor(
        "scheduled_charging_start_time",
        "scheduled_charging_start_time",
        "Charging Start Time",
        json!({ "device_class": "timestamp" }),
    );
    b.sensor(
        "time_to_full_charge",
        "time_to_full_charge",
        "Charging Time Remaining",
        json!({
            "device_class": "duration",
            "state_class": "measurement",
            "unit_of_measurement": "h",
            "icon": "mdi:timer"
        }),
    );
    b.sensor(
        "download_perc",
        "download_perc",
        "Software Update Download",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "state_class": "measurement",
            "unit_of_measurement": "%",
            "suggested_display_precision": 0,
            "icon": "mdi:download"
        }),
    );
    b.sensor(
        "install_perc",
        "install_perc",
        "Software Update Installation",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "state_class": "measurement",
            "unit_of_measurement": "%",
            "suggested_display_precision": 0,
            "icon": "mdi:update"
        }),
    );

    // Software update component
    {
        let mut m = Map::new();
        m.insert("state_topic".to_owned(), json!(b.topic("software_update")));
        m.insert("name".to_owned(), json!("Update"));
        m.insert("device_class".to_owned(), json!("firmware"));
        m.insert("entity_category".to_owned(), json!("diagnostic"));
        b.insert("update", "update", m);
    }

    b.sensor(
        "sun_roof_state",
        "sun_roof_state",
        "Sunroof State",
        json!({
            "icon": "mdi:car-convertible",
            "value_template": "{{ value | replace('_', ' ') | title }}"
        }),
    );
    b.sensor(
        "sun_roof_percent_open",
        "sun_roof_percent_open",
        "Sunroof Open",
        json!({
            "state_class": "measurement",
            "unit_of_measurement": "%",
            "suggested_display_precision": 0,
            "icon": "mdi:car-convertible"
        }),
    );

    // TPMS pressures
    for (id, name) in [
        ("tpms_pressure_fl", "Tire Pressure (Front Left)"),
        ("tpms_pressure_fr", "Tire Pressure (Front Right)"),
        ("tpms_pressure_rl", "Tire Pressure (Rear Left)"),
        ("tpms_pressure_rr", "Tire Pressure (Rear Right)"),
    ] {
        let mut props = json!({
            "device_class": "pressure",
            "state_class": "measurement",
            "unit_of_measurement": press_unit,
            "suggested_display_precision": 1,
            "icon": "mdi:gauge"
        });
        if let Some(tpl) = press_template {
            props["value_template"] = json!(tpl);
        }
        b.sensor(id, id, name, props);
    }

    // Active route sensors
    let active_route_topic = b.topic("active_route");
    let route_avail = active_route_availability(&active_route_topic);

    b.sensor(
        "active_route_destination",
        "active_route",
        "Active Route Destination",
        json!({
            "icon": "mdi:map-marker",
            "value_template": active_route_value_template("destination"),
            "availability": route_avail
        }),
    );
    b.sensor(
        "active_route_energy_at_arrival",
        "active_route",
        "Active Route Energy At Arrival",
        json!({
            "device_class": "battery",
            "unit_of_measurement": "%",
            "icon": "mdi:battery-80",
            "value_template": active_route_value_template("energy_at_arrival"),
            "availability": route_avail
        }),
    );
    {
        let dist_tpl = if is_imperial {
            active_route_value_template("miles_to_arrival")
        } else {
            "{% if value_json is mapping and not value_json.get('error') and value_json.get('miles_to_arrival') is not none %}{{ (value_json.get('miles_to_arrival') | float * 1.609344) | round(1) }}{% endif %}".to_owned()
        };
        let route_dist_unit = if is_imperial { "mi" } else { "km" };
        b.sensor(
            "active_route_distance_to_arrival",
            "active_route",
            "Active Route Distance To Arrival",
            json!({
                "device_class": "distance",
                "unit_of_measurement": route_dist_unit,
                "icon": "mdi:map-marker-distance",
                "value_template": dist_tpl,
                "availability": route_avail
            }),
        );
    }
    b.sensor(
        "active_route_minutes_to_arrival",
        "active_route",
        "Active Route Minutes To Arrival",
        json!({
            "device_class": "duration",
            "unit_of_measurement": "min",
            "icon": "mdi:clock-outline",
            "value_template": active_route_value_template("minutes_to_arrival"),
            "availability": route_avail
        }),
    );
    b.sensor(
        "active_route_traffic_minutes_delay",
        "active_route",
        "Active Route Traffic Minutes Delay",
        json!({
            "device_class": "duration",
            "unit_of_measurement": "min",
            "icon": "mdi:clock-alert-outline",
            "value_template": active_route_value_template("traffic_minutes_delay"),
            "availability": route_avail
        }),
    );

    // Device trackers
    {
        let mut m = Map::new();
        m.insert(
            "json_attributes_topic".to_owned(),
            json!(b.topic("location")),
        );
        m.insert("name".to_owned(), Value::Null);
        m.insert("icon".to_owned(), json!("mdi:crosshairs-gps"));
        b.insert("location", "device_tracker", m);
    }
    {
        let mut m = Map::new();
        m.insert(
            "json_attributes_topic".to_owned(),
            json!(active_route_topic),
        );
        m.insert("name".to_owned(), json!("Active Route Location"));
        m.insert("icon".to_owned(), json!("mdi:crosshairs-gps"));
        m.insert(
            "json_attributes_template".to_owned(),
            json!("{% if value_json is mapping and not value_json.get('error') and value_json.get('location') is mapping %}{{ value_json.get('location') | tojson }}{% else %}{}{% endif %}"),
        );
        m.insert("availability".to_owned(), route_avail);
        b.insert("active_route_location", "device_tracker", m);
    }

    // Binary sensors
    {
        let mut m = Map::new();
        m.insert("state_topic".to_owned(), json!(b.topic("healthy")));
        m.insert("name".to_owned(), json!("Health"));
        m.insert("device_class".to_owned(), json!("problem"));
        m.insert("entity_category".to_owned(), json!("diagnostic"));
        m.insert("payload_on".to_owned(), json!("false"));
        m.insert("payload_off".to_owned(), json!("true"));
        m.insert("icon".to_owned(), json!("mdi:heart-pulse"));
        b.insert("healthy", "binary_sensor", m);
    }

    b.binary_true_false(
        "sun_roof_installed",
        "sun_roof_installed",
        "Sunroof Installed",
        json!({
            "entity_category": "diagnostic",
            "enabled_by_default": false,
            "icon": "mdi:car-convertible"
        }),
    );
    b.binary_true_false(
        "service_mode",
        "service_mode",
        "Service Mode",
        json!({ "device_class": "running", "icon": "mdi:wrench" }),
    );
    for (id, name) in [
        ("tpms_soft_warning_fl", "Tire Soft (Front Left)"),
        ("tpms_soft_warning_fr", "Tire Soft (Front Right)"),
        ("tpms_soft_warning_rl", "Tire Soft (Rear Left)"),
        ("tpms_soft_warning_rr", "Tire Soft (Rear Right)"),
    ] {
        b.binary_true_false(
            id,
            id,
            name,
            json!({
                "device_class": "problem",
                "entity_category": "diagnostic",
                "icon": "mdi:car-tire-alert"
            }),
        );
    }
    b.binary_true_false(
        "sentry_mode",
        "sentry_mode",
        "Sentry Mode",
        json!({ "device_class": "running", "icon": "mdi:cctv" }),
    );
    b.binary_true_false(
        "windows_open",
        "windows_open",
        "Windows",
        json!({ "device_class": "window", "icon": "mdi:car-door" }),
    );
    for (id, name) in [
        ("driver_front_window_open", "Window (Driver Front)"),
        ("driver_rear_window_open", "Window (Driver Rear)"),
        ("passenger_front_window_open", "Window (Passenger Front)"),
        ("passenger_rear_window_open", "Window (Passenger Rear)"),
    ] {
        b.binary_true_false(
            id,
            id,
            name,
            json!({ "device_class": "window", "icon": "mdi:car-door" }),
        );
    }
    b.binary_true_false(
        "doors_open",
        "doors_open",
        "Doors",
        json!({ "device_class": "door", "icon": "mdi:car-door" }),
    );
    for (id, name) in [
        ("driver_front_door_open", "Door (Driver Front)"),
        ("driver_rear_door_open", "Door (Driver Rear)"),
        ("passenger_front_door_open", "Door (Passenger Front)"),
        ("passenger_rear_door_open", "Door (Passenger Rear)"),
    ] {
        b.binary_true_false(
            id,
            id,
            name,
            json!({ "device_class": "door", "icon": "mdi:car-door" }),
        );
    }
    b.binary_true_false(
        "trunk_open",
        "trunk_open",
        "Trunk",
        json!({ "device_class": "door", "icon": "mdi:car" }),
    );
    b.binary_true_false(
        "frunk_open",
        "frunk_open",
        "Frunk",
        json!({ "device_class": "door", "icon": "mdi:car" }),
    );
    b.binary_true_false(
        "is_user_present",
        "is_user_present",
        "User",
        json!({ "device_class": "presence", "icon": "mdi:human-greeting" }),
    );
    b.binary_true_false(
        "is_climate_on",
        "is_climate_on",
        "Climate",
        json!({ "device_class": "running", "icon": "mdi:air-conditioner" }),
    );
    b.binary_true_false(
        "is_preconditioning",
        "is_preconditioning",
        "Preconditioning",
        json!({ "device_class": "running", "icon": "mdi:air-conditioner" }),
    );
    b.binary_true_false(
        "plugged_in",
        "plugged_in",
        "Plug",
        json!({ "device_class": "plug", "icon": "mdi:ev-station" }),
    );
    b.binary_true_false(
        "charge_port_door_open",
        "charge_port_door_open",
        "Charge Port",
        json!({ "device_class": "opening", "icon": "mdi:ev-plug-tesla" }),
    );

    // Lock - inverted (locked when "false")
    {
        let mut m = Map::new();
        m.insert("state_topic".to_owned(), json!(b.topic("locked")));
        m.insert("name".to_owned(), json!("Lock"));
        m.insert("device_class".to_owned(), json!("lock"));
        m.insert("payload_on".to_owned(), json!("false"));
        m.insert("payload_off".to_owned(), json!("true"));
        b.insert("locked", "binary_sensor", m);
    }

    b.cmps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_summary() -> VehicleSummary {
        VehicleSummary {
            car_id: 1,
            vin: "5YJ3E1EA7MF000001".to_owned(),
            display_name: Some("Model 3".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: Some("74D".to_owned()),
            exterior_color: Some("MidnightSilver".to_owned()),
            wheel_type: Some("Pinwheel18CapKit".to_owned()),
            spoiler_type: Some("Passive".to_owned()),
            version: Some("2024.38.7".to_owned()),
            state: "online".to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn legacy_discovery_topics_match_all_62_upstream_entities() {
        let cfg = MqttConfig::default();
        let topics = legacy_discovery_topics(&cfg, 1);
        assert_eq!(topics.len(), 62);
        assert_eq!(topics[0], "homeassistant/sensor/teslamate_1/display_name/config");
        assert_eq!(topics[61], "homeassistant/sensor/teslamate_1/tpms_pressure_rr_psi/config");
        assert!(topics.contains(&"homeassistant/device_tracker/teslamate_1/location/config".to_owned()));
        assert!(topics.contains(&"homeassistant/binary_sensor/teslamate_1/locked/config".to_owned()));

        let ns_cfg = MqttConfig {
            namespace: Some("fleet".to_owned()),
            discovery_prefix: "ha".to_owned(),
            ..Default::default()
        };
        let ns_topics = legacy_discovery_topics(&ns_cfg, 3);
        assert_eq!(ns_topics.len(), 62);
        assert_eq!(ns_topics[0], "ha/sensor/teslamate_fleet_3/display_name/config");
    }

    #[test]
    fn builds_device_discovery_json_with_default_metric_units_and_metadata() {
        let cfg = MqttConfig::default();
        let summary = sample_summary();
        let (topic, payload) = build_device_discovery_message(&cfg, &summary);
        assert_eq!(topic, "homeassistant/device/teslamate_1/config");

        let v: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["dev"]["ids"], json!(["teslamate_car_1"]));
        assert_eq!(v["dev"]["mf"], "Tesla");
        assert_eq!(v["dev"]["name"], "Model 3");
        assert_eq!(v["dev"]["sw"], "2024.38.7");
        assert_eq!(v["dev"]["sn"], "5YJ3E1EA7MF000001");
        assert_eq!(
            v["dev"]["mdl"],
            "Model 3 74D (Midnight Silver, Pinwheel 18\" Cap Kit Wheels, Passive Spoiler)"
        );
        assert_eq!(v["o"]["name"], "TeslaMate");
        assert!(v["availability"].is_array());

        let cmps = v["cmps"].as_object().unwrap();
        assert_eq!(cmps.len(), 85);
        assert_eq!(cmps["battery_level"]["p"], "sensor");
        assert_eq!(cmps["battery_level"]["state_topic"], "teslamate/cars/1/battery_level");
        assert_eq!(cmps["battery_level"]["unique_id"], "teslamate_1_battery_level");
        assert_eq!(cmps["odometer"]["unit_of_measurement"], "km");
        assert_eq!(cmps["speed"]["unit_of_measurement"], "km/h");
        assert_eq!(cmps["inside_temp"]["unit_of_measurement"], "°C");
        assert_eq!(cmps["tpms_pressure_fl"]["unit_of_measurement"], "bar");
        assert_eq!(cmps["location"]["p"], "device_tracker");
        assert_eq!(cmps["location"]["json_attributes_topic"], "teslamate/cars/1/location");
        assert_eq!(cmps["locked"]["p"], "binary_sensor");
        assert_eq!(cmps["locked"]["payload_on"], "false");
        assert_eq!(cmps["locked"]["payload_off"], "true");
        assert_eq!(cmps["update"]["p"], "update");
    }

    #[test]
    fn builds_device_discovery_with_namespace_and_imperial_units() {
        let cfg = MqttConfig {
            namespace: Some("home".to_owned()),
            discovery_prefix: "ha_custom".to_owned(),
            unit_of_length: "mi".to_owned(),
            unit_of_temperature: "F".to_owned(),
            unit_of_pressure: "psi".to_owned(),
            ..Default::default()
        };
        let mut summary = sample_summary();
        summary.car_id = 2;
        summary.display_name = None;

        let (topic, payload) = build_device_discovery_message(&cfg, &summary);
        assert_eq!(topic, "ha_custom/device/teslamate_home_2/config");

        let v: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["dev"]["ids"], json!(["teslamate_home_car_2"]));
        assert_eq!(v["dev"]["name"], "Tesla #2");

        let cmps = v["cmps"].as_object().unwrap();
        assert_eq!(cmps["odometer"]["state_topic"], "teslamate/home/cars/2/odometer");
        assert_eq!(cmps["odometer"]["unit_of_measurement"], "mi");
        assert!(cmps["odometer"]["value_template"].as_str().unwrap().contains("0.621371"));
        assert_eq!(cmps["speed"]["unit_of_measurement"], "mph");
        assert_eq!(cmps["elevation"]["unit_of_measurement"], "ft");
        assert_eq!(cmps["outside_temp"]["unit_of_measurement"], "°F");
        assert!(cmps["outside_temp"]["value_template"].as_str().unwrap().contains("32"));
        assert_eq!(cmps["tpms_pressure_rr"]["unit_of_measurement"], "psi");
        assert!(cmps["tpms_pressure_rr"]["value_template"].as_str().unwrap().contains("14.5038"));
        assert_eq!(cmps["active_route_distance_to_arrival"]["unit_of_measurement"], "mi");
    }

    #[test]
    fn update_available_is_binary_sensor_and_namespace_slashes_are_sanitized() {
        let cfg = MqttConfig {
            namespace: Some("home/garage".to_owned()),
            discovery_prefix: "homeassistant".to_owned(),
            ..Default::default()
        };
        let summary = sample_summary();
        let (topic, payload) = build_device_discovery_message(&cfg, &summary);
        assert_eq!(topic, "homeassistant/device/teslamate_home_garage_1/config");
        let v: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["dev"]["ids"], json!(["teslamate_home_garage_car_1"]));
        assert_eq!(v["cmps"]["update_available"]["p"], "binary_sensor");
    }
}
