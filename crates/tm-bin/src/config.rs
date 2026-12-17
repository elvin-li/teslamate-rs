use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use clap::Parser;
use tm_db::{DbConfig, SslConfig};
use tm_io::MqttConfig;

#[derive(Clone, Debug, Parser)]
#[command(
    name = "teslamate-rs",
    version,
    about = "Ultra-lean Rust TeslaMate logger & integrated dashboard",
    mut_args(|arg| arg.hide_env_values(true))
)]
pub struct AppConfig {
    #[arg(long, env = "DATABASE_URL")]
    pub database_url: Option<String>,

    #[arg(long, env = "DATABASE_USER", default_value = "postgres")]
    pub database_user: String,

    #[arg(long, env = "DATABASE_PASS", default_value = "postgres")]
    pub database_pass: String,

    #[arg(long, env = "DATABASE_HOST", default_value = "localhost")]
    pub database_host: String,

    #[arg(long, env = "DATABASE_PORT", default_value_t = 5432)]
    pub database_port: u16,

    #[arg(long, env = "DATABASE_NAME", default_value = "teslamate")]
    pub database_name: String,

    #[arg(long, env = "DATABASE_SOCKET_DIR")]
    pub database_socket_dir: Option<PathBuf>,

    #[arg(long, env = "DATABASE_POOL_SIZE", default_value_t = 3)]
    pub database_pool_size: u32,

    #[arg(long, env = "DATABASE_TIMEOUT", default_value_t = 60_000)]
    pub database_timeout_ms: u64,

    #[arg(long, env = "DATABASE_SSL", default_value = "false")]
    pub database_ssl: String,

    #[arg(long, env = "DATABASE_SSL_CA_CERT_FILE")]
    pub database_ssl_ca_cert_file: Option<PathBuf>,

    #[arg(long, env = "ENCRYPTION_KEY")]
    pub encryption_key: Option<String>,

    #[arg(long, env = "IMPORT_DIR")]
    pub import_dir: Option<PathBuf>,

    #[arg(long, env = "SRTM_CACHE_DIR")]
    pub srtm_cache_dir: Option<PathBuf>,

    #[arg(long, env = "DEFAULT_GEOFENCE")]
    pub default_geofence: Option<String>,

    #[arg(long, env = "TZ", default_value = "UTC")]
    pub tz: String,

    #[arg(long, env = "DISABLE_MQTT", default_value_t = false)]
    pub disable_mqtt: bool,

    #[arg(long, env = "MQTT_HOST", default_value = "localhost")]
    pub mqtt_host: String,

    #[arg(long, env = "MQTT_PORT", default_value_t = 1883)]
    pub mqtt_port: u16,

    #[arg(long, env = "MQTT_USERNAME")]
    pub mqtt_username: Option<String>,

    #[arg(long, env = "MQTT_PASSWORD")]
    pub mqtt_password: Option<String>,

    #[arg(long, env = "MQTT_NAMESPACE")]
    pub mqtt_namespace: Option<String>,

    #[arg(long, env = "MQTT_TLS", default_value_t = false)]
    pub mqtt_tls: bool,

    #[arg(long, env = "MQTT_TLS_ACCEPT_INVALID_CERTS", default_value_t = false)]
    pub mqtt_tls_accept_invalid_certs: bool,

    #[arg(long, env = "PORT", default_value_t = 4000)]
    pub port: u16,

    #[arg(long, env = "HTTP_BINDING_ADDRESS", default_value = "0.0.0.0")]
    pub http_binding_address: String,

    #[arg(long, env = "TESLA_WSS_USE_VIN", default_value_t = false)]
    pub tesla_wss_use_vin: bool,

    #[arg(long, env = "MQTT_HOME_ASSISTANT_DISCOVERY", default_value_t = false)]
    pub mqtt_home_assistant_discovery: bool,

    #[arg(
        long,
        env = "MQTT_HOME_ASSISTANT_DISCOVERY_PREFIX",
        default_value = "homeassistant"
    )]
    pub mqtt_home_assistant_discovery_prefix: String,

    #[arg(long, env = "DISABLE_TERRAIN", default_value_t = false)]
    pub disable_terrain: bool,

    #[arg(long, env = "DISABLE_TESLA_API", default_value_t = false)]
    pub disable_tesla_api: bool,

    #[arg(long, env = "BACKUP_DIR")]
    pub backup_dir: Option<PathBuf>,

    #[arg(long, env = "BACKUP_SCHEDULE_HOURS", default_value_t = 0)]
    pub backup_schedule_hours: u64,

    #[arg(long, env = "BACKUP_RETENTION_COUNT", default_value_t = 14)]
    pub backup_retention_count: usize,

    #[arg(long, env = "PG_DUMP_BIN")]
    pub pg_dump_bin: Option<String>,

    #[arg(long, env = "GRAFANA_DASHBOARDS_DIR")]
    pub grafana_dashboards_dir: Option<PathBuf>,

    #[arg(long, env = "AUTH_USERNAME", default_value = "admin")]
    pub auth_username: String,

    #[arg(long, env = "AUTH_PASSWORD")]
    pub auth_password: Option<String>,
}

impl AppConfig {
    pub fn to_db_config(&self) -> Result<DbConfig, String> {
        let ssl = match self.database_ssl.as_str() {
            "true" => {
                let ca = self
                    .database_ssl_ca_cert_file
                    .clone()
                    .ok_or_else(|| "DATABASE_SSL_CA_CERT_FILE must be set when DATABASE_SSL=true".to_owned())?;
                SslConfig::VerifyPeer { ca_cert_file: ca }
            }
            "noverify" => SslConfig::NoVerify,
            _ => SslConfig::Disable,
        };

        Ok(DbConfig {
            database_url: self.database_url.clone().filter(|s| !s.is_empty()),
            user: self.database_user.clone(),
            pass: self.database_pass.clone(),
            host: self.database_host.clone(),
            port: self.database_port,
            name: self.database_name.clone(),
            socket_dir: self.database_socket_dir.clone(),
            pool_size: self.database_pool_size.max(1),
            timeout_ms: self.database_timeout_ms,
            idle_timeout_secs: 60,
            ssl,
        })
    }

    #[cfg(test)]
    pub fn to_mqtt_config(&self) -> MqttConfig {
        self.to_mqtt_config_with_units("km", "C", "bar")
    }

    pub fn to_mqtt_config_with_units(
        &self,
        unit_of_length: &str,
        unit_of_temperature: &str,
        unit_of_pressure: &str,
    ) -> MqttConfig {
        MqttConfig {
            host: self.mqtt_host.clone(),
            port: self.mqtt_port,
            username: self.mqtt_username.clone().filter(|s| !s.is_empty()),
            password: self.mqtt_password.clone().filter(|s| !s.is_empty()),
            namespace: self.mqtt_namespace.clone().filter(|s| !s.is_empty()),
            tls: self.mqtt_tls,
            tls_accept_invalid_certs: self.mqtt_tls_accept_invalid_certs,
            default_geofence: self.default_geofence.clone().filter(|s| !s.is_empty()),
            discovery_enabled: self.mqtt_home_assistant_discovery,
            discovery_prefix: if self.mqtt_home_assistant_discovery_prefix.trim().is_empty() {
                "homeassistant".to_owned()
            } else {
                self.mqtt_home_assistant_discovery_prefix.trim().to_owned()
            },
            unit_of_length: unit_of_length.to_owned(),
            unit_of_temperature: unit_of_temperature.to_owned(),
            unit_of_pressure: unit_of_pressure.to_owned(),
        }
    }

    pub fn http_socket_addr(&self) -> SocketAddr {
        let ip: IpAddr = self
            .http_binding_address
            .parse()
            .unwrap_or_else(|_| IpAddr::from([0, 0, 0, 0]));
        SocketAddr::new(ip, self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use tm_db::build_connect_options;

    #[test]
    fn cli_hides_secret_env_values_per_upstream_convention() {
        let cmd = AppConfig::command();
        cmd.clone().debug_assert();
        let env_args: Vec<_> = cmd
            .get_arguments()
            .filter(|a| a.get_env().is_some())
            .collect();
        assert!(!env_args.is_empty());
        assert!(env_args.iter().all(|a| a.is_hide_env_values_set()));
    }

    #[test]
    fn parses_split_database_vars_with_special_character_password() {
        let cfg = AppConfig::try_parse_from([
            "teslamate-rs",
            "--database-user",
            "tm_user",
            "--database-pass",
            "p@ss/w:o#rd?%&+=!",
            "--database-host",
            "127.0.0.1",
            "--database-port",
            "5432",
            "--database-name",
            "teslamate",
            "--port",
            "4001",
            "--mqtt-namespace",
            "home",
        ])
        .unwrap();

        assert_eq!(cfg.port, 4001);
        assert_eq!(cfg.database_pool_size, 3);
        let db = cfg.to_db_config().unwrap();
        let opts = build_connect_options(&db).unwrap();
        assert_eq!(opts.get_host(), "127.0.0.1");
        assert_eq!(opts.get_username(), "tm_user");
        assert_eq!(opts.get_database(), Some("teslamate"));

        let mqtt = cfg.to_mqtt_config();
        assert_eq!(mqtt.namespace.as_deref(), Some("home"));
        assert_eq!(mqtt.port, 1883);
    }

    #[test]
    fn parses_database_url_and_ssl_modes() {
        let cfg = AppConfig::try_parse_from([
            "teslamate-rs",
            "--database-url",
            "postgres://u:p%40ss@db.local:5433/tm_db",
            "--database-ssl",
            "noverify",
            "--http-binding-address",
            "127.0.0.1",
        ])
        .unwrap();
        let db = cfg.to_db_config().unwrap();
        let opts = build_connect_options(&db).unwrap();
        assert_eq!(opts.get_host(), "db.local");
        assert_eq!(opts.get_port(), 5433);
        assert_eq!(cfg.http_socket_addr().to_string(), "127.0.0.1:4000");

        let bad_ssl = AppConfig::try_parse_from(["teslamate-rs", "--database-ssl", "true"]).unwrap();
        assert!(bad_ssl.to_db_config().is_err());
    }

    #[test]
    fn parses_ha_discovery_and_terrain_flags() {
        let cfg = AppConfig::try_parse_from([
            "teslamate-rs",
            "--mqtt-home-assistant-discovery",
            "--mqtt-home-assistant-discovery-prefix",
            "ha_custom",
            "--disable-terrain",
            "--disable-tesla-api",
        ])
        .unwrap();
        assert!(cfg.mqtt_home_assistant_discovery);
        assert_eq!(cfg.mqtt_home_assistant_discovery_prefix, "ha_custom");
        assert!(cfg.disable_terrain);
        assert!(cfg.disable_tesla_api);

        let mqtt = cfg.to_mqtt_config_with_units("mi", "F", "psi");
        assert!(mqtt.discovery_enabled);
        assert_eq!(mqtt.discovery_prefix, "ha_custom");
        assert_eq!(mqtt.unit_of_length, "mi");
        assert_eq!(mqtt.unit_of_temperature, "F");
        assert_eq!(mqtt.unit_of_pressure, "psi");
    }

    #[test]
    fn parses_backup_config_flags() {
        let cfg = AppConfig::try_parse_from([
            "teslamate-rs",
            "--backup-dir",
            "/tmp/tm-backups",
            "--backup-schedule-hours",
            "12",
            "--backup-retention-count",
            "7",
            "--pg-dump-bin",
            "/usr/local/bin/pg_dump",
        ])
        .unwrap();
        assert_eq!(cfg.backup_dir, Some(PathBuf::from("/tmp/tm-backups")));
        assert_eq!(cfg.backup_schedule_hours, 12);
        assert_eq!(cfg.backup_retention_count, 7);
        assert_eq!(cfg.pg_dump_bin.as_deref(), Some("/usr/local/bin/pg_dump"));
    }
}
