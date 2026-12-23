use chrono::NaiveDate;
use rust_decimal::Decimal;
use tm_db::queries::{CarUpsert, upsert_car};
use tm_db::{DbConfig, NewPosition, PositionBatcher, create_pool, run_migrations};
use tokio::sync::watch;

fn test_db_config(name: &str) -> DbConfig {
    let raw_host = std::env::var("PGHOST").unwrap_or_else(|_| "localhost".to_owned());
    let (host, socket_dir) = if raw_host.starts_with('/') {
        ("localhost".to_owned(), Some(std::path::PathBuf::from(raw_host)))
    } else {
        (raw_host, None)
    };
    let port = std::env::var("PGPORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(5432);
    let user = std::env::var("PGUSER")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "postgres".to_owned());
    let pass = std::env::var("PGPASSWORD").unwrap_or_default();
    DbConfig {
        host,
        port,
        user,
        pass,
        name: name.to_owned(),
        socket_dir,
        pool_size: 2,
        idle_timeout_secs: 5,
        ..Default::default()
    }
}

#[tokio::test]
async fn shutdown_signal_flushes_all_pending_positions_with_zero_loss() {
    let db_name = format!("teslamate_rs_shutdown_test_{}", std::process::id());
    let admin = create_pool(&test_db_config("postgres"))
        .await
        .expect("connect postgres admin db");
    sqlx::query(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1 AND pid <> pg_backend_pid()",
    )
    .bind(&db_name)
    .execute(&admin)
    .await
    .ok();
    sqlx::query(&format!("DROP DATABASE IF EXISTS {db_name}"))
        .execute(&admin)
        .await
        .expect("drop old scratch test db");
    sqlx::query(&format!("CREATE DATABASE {db_name}"))
        .execute(&admin)
        .await
        .expect("create scratch test db");

    let pool = create_pool(&test_db_config(&db_name))
        .await
        .expect("connect scratch test db");
    run_migrations(&pool).await.unwrap();

    let car = upsert_car(
        &pool,
        &CarUpsert {
            eid: 7777,
            vid: 8888,
            vin: "LRW3SHUTDOWN00001".to_owned(),
            name: Some("Shutdown Test".to_owned()),
            model: Some("3".to_owned()),
            trim_badging: None,
            marketing_name: None,
            exterior_color: None,
            spoiler_type: None,
            wheel_type: None,
        },
    )
    .await
    .unwrap();

    sqlx::query("DELETE FROM public.positions WHERE car_id = $1")
        .bind(car.car.id)
        .execute(&pool)
        .await
        .unwrap();

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let pool_clone = pool.clone();
    let car_id = car.car.id;

    let handle = tokio::spawn(async move {
        let mut batcher = PositionBatcher::new(pool_clone);
        let dt = NaiveDate::from_ymd_opt(2026, 7, 1)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        // Enqueue 7 positions (below 15 threshold so they remain in memory)
        for i in 0..7 {
            let flushed = batcher
                .enqueue(NewPosition {
                    date: dt + chrono::Duration::seconds(i),
                    latitude: Decimal::new(31230416, 6),
                    longitude: Decimal::new(121473701, 6),
                    speed: Some(45),
                    power: Some(12),
                    odometer: Some(500.0 + i as f64),
                    ideal_battery_range_km: None,
                    battery_level: Some(77),
                    outside_temp: None,
                    elevation: Some(15),
                    fan_status: None,
                    driver_temp_setting: None,
                    passenger_temp_setting: None,
                    is_climate_on: None,
                    is_rear_defroster_on: None,
                    is_front_defroster_on: None,
                    car_id,
                    drive_id: None,
                    inside_temp: None,
                    battery_heater: None,
                    battery_heater_on: None,
                    battery_heater_no_power: None,
                    est_battery_range_km: None,
                    rated_battery_range_km: None,
                    usable_battery_level: None,
                    tpms_pressure_fl: None,
                    tpms_pressure_fr: None,
                    tpms_pressure_rl: None,
                    tpms_pressure_rr: None,
                })
                .await
                .unwrap();
            assert_eq!(flushed, 0);
        }
        assert_eq!(batcher.pending_len(), 7);

        shutdown_rx.changed().await.unwrap();
        let flushed_on_exit = batcher.flush().await.unwrap();
        assert_eq!(flushed_on_exit, 7);
        assert_eq!(batcher.pending_len(), 0);
    });

    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let _ = shutdown_tx.send(true);
    handle.await.unwrap();

    let (count,): (i64,) = sqlx::query_as("SELECT count(*) FROM public.positions WHERE car_id = $1")
        .bind(car.car.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 7, "all 7 buffered positions must be flushed on shutdown");
    pool.close().await;

    sqlx::query(&format!("DROP DATABASE IF EXISTS {db_name}"))
        .execute(&admin)
        .await
        .ok();
    admin.close().await;
}
