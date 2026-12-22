SELECT *
FROM (
  WITH data AS (
    SELECT
      floor(extract(epoch FROM start_date)) * 1000 AS start_date_ts,
      ceil(extract(epoch FROM end_date)) * 1000 AS end_date_ts,
      car.id AS car_id,
      CASE
        WHEN start_geofence.id IS NULL THEN CONCAT('new?lat=', start_position.latitude, '&lng=', start_position.longitude)
        WHEN start_geofence.id IS NOT NULL THEN CONCAT(start_geofence.id, '/edit')
      END AS start_path,
      CASE
        WHEN end_geofence.id IS NULL THEN CONCAT('new?lat=', end_position.latitude, '&lng=', end_position.longitude)
        WHEN end_geofence.id IS NOT NULL THEN CONCAT(end_geofence.id, '/edit')
      END AS end_path,
      TO_CHAR((duration_min * INTERVAL '1 minute'), 'HH24:MI') AS duration_str,
      drives.id AS drive_id,
      start_date,
      end_date,
      COALESCE(start_geofence.name, CONCAT_WS(', ', COALESCE(start_address.name, nullif(CONCAT_WS(' ', start_address.road, start_address.house_number), '')), COALESCE(start_address.city, start_address.neighbourhood))) AS start_address,
      COALESCE(end_geofence.name, CONCAT_WS(', ', COALESCE(end_address.name, nullif(CONCAT_WS(' ', end_address.road, end_address.house_number), '')), COALESCE(end_address.city, end_address.neighbourhood))) AS end_address,
      duration_min,
      distance,
      start_position.battery_level AS start_battery_level,
      end_position.battery_level AS end_battery_level,
      CASE $6::preferred_range
        WHEN 'ideal' THEN start_ideal_range_km - end_ideal_range_km
        WHEN 'rated' THEN start_rated_range_km - end_rated_range_km
      END AS range_diff,
      car.efficiency AS car_efficiency,
      outside_temp_avg,
      distance / NULLIF(coalesce(NULLIF(duration_min, 0) * 60, extract(epoch FROM end_date - start_date)), 0) * 3600 AS avg_speed,
      speed_max,
      power_max,
      ascent,
      descent
    FROM public.drives
    LEFT JOIN public.addresses start_address ON start_address_id = start_address.id
    LEFT JOIN public.addresses end_address ON end_address_id = end_address.id
    LEFT JOIN public.positions start_position ON start_position_id = start_position.id
    LEFT JOIN public.positions end_position ON end_position_id = end_position.id
    LEFT JOIN public.geofences start_geofence ON start_geofence_id = start_geofence.id
    LEFT JOIN public.geofences end_geofence ON end_geofence_id = end_geofence.id
    LEFT JOIN public.cars car ON car.id = drives.car_id
    WHERE start_date BETWEEN $2 AND $3 AND drives.car_id = $1
      AND public.convert_km(distance::numeric, $4::unit_of_length::text) >= $7::numeric
      AND public.convert_km(distance::numeric, $4::unit_of_length::text) / NULLIF(coalesce(NULLIF(duration_min, 0) * 60, extract(epoch FROM end_date - start_date)), 0) * 3600 >= $8::numeric
      AND ($9::integer[] IS NULL OR start_geofence.id = ANY($9) OR end_geofence.id = ANY($9))
  ),
  reduced_range_info AS (
    SELECT
      p.drive_id,
      (sum(CASE WHEN p.battery_level - p.usable_battery_level > 0 THEN 1 ELSE 0 END) * 4 > count(*)) AS reduced_range
    FROM public.positions p
    JOIN data d ON p.drive_id = d.drive_id
    WHERE $14::boolean
      AND p.car_id = $1
      AND p.date >= (SELECT min(start_date) - INTERVAL '1 hour' FROM data)
      AND p.date <= (SELECT COALESCE(max(end_date), NOW() AT TIME ZONE 'UTC') + INTERVAL '1 hour' FROM data)
      AND p.ideal_battery_range_km IS NOT NULL
    GROUP BY p.drive_id
  )
  SELECT
    start_date_ts,
    end_date_ts,
    car_id,
    start_path,
    end_path,
    duration_str,
    data.drive_id,
    start_date,
    start_address,
    end_address,
    duration_min,
    public.convert_km(distance::numeric, $4::unit_of_length::text) AS distance,
    start_battery_level,
    end_battery_level,
    public.convert_celsius(outside_temp_avg, $5::unit_of_temperature::text) AS outside_temp,
    public.convert_km(avg_speed::numeric, $4::unit_of_length::text) AS speed_avg,
    public.convert_km(speed_max::numeric, $4::unit_of_length::text) AS speed_max,
    power_max,
    reduced_range AS has_reduced_range,
    CASE
      WHEN range_diff > 0 AND 'by distance' = $11::text THEN distance / range_diff
      WHEN 'slope-adjusted' = $11::text THEN
        distance * car_efficiency
        / nullif((
             (range_diff) * car_efficiency
             + 2100 * 0.85 * 9.81 * descent / 3600 / 1000
             - 2100 * 9.81 * ascent / 3600 / 1000
        ), 0)
      ELSE NULL
    END AS efficiency,
    range_diff * car_efficiency AS consumption_kwh,
    range_diff * car_efficiency / NULLIF(public.convert_km(distance::numeric, $4::unit_of_length::text), 0) * 1000 AS consumption_wh_per_distance
  FROM data
    LEFT JOIN reduced_range_info ON data.drive_id = reduced_range_info.drive_id
  WHERE
    $10::text IS NULL
    OR start_address ILIKE ('%' || $10 || '%')
    OR end_address ILIKE ('%' || $10 || '%')
) AS drives_list
ORDER BY
  CASE WHEN $12::text = 'start_date' AND $13::text = 'asc' THEN start_date END ASC NULLS LAST,
  CASE WHEN $12::text = 'start_date' AND $13::text = 'desc' THEN start_date END DESC NULLS LAST,
  CASE WHEN $12::text = 'start_address' AND $13::text = 'asc' THEN start_address END ASC NULLS LAST,
  CASE WHEN $12::text = 'start_address' AND $13::text = 'desc' THEN start_address END DESC NULLS LAST,
  CASE WHEN $12::text = 'end_address' AND $13::text = 'asc' THEN end_address END ASC NULLS LAST,
  CASE WHEN $12::text = 'end_address' AND $13::text = 'desc' THEN end_address END DESC NULLS LAST,
  CASE WHEN $12::text = 'duration_min' AND $13::text = 'asc' THEN duration_min END ASC NULLS LAST,
  CASE WHEN $12::text = 'duration_min' AND $13::text = 'desc' THEN duration_min END DESC NULLS LAST,
  CASE WHEN $12::text = 'distance' AND $13::text = 'asc' THEN distance END ASC NULLS LAST,
  CASE WHEN $12::text = 'distance' AND $13::text = 'desc' THEN distance END DESC NULLS LAST,
  CASE WHEN $12::text = 'start_battery_level' AND $13::text = 'asc' THEN start_battery_level END ASC NULLS LAST,
  CASE WHEN $12::text = 'start_battery_level' AND $13::text = 'desc' THEN start_battery_level END DESC NULLS LAST,
  CASE WHEN $12::text = 'end_battery_level' AND $13::text = 'asc' THEN end_battery_level END ASC NULLS LAST,
  CASE WHEN $12::text = 'end_battery_level' AND $13::text = 'desc' THEN end_battery_level END DESC NULLS LAST,
  CASE WHEN $12::text = 'outside_temp' AND $13::text = 'asc' THEN outside_temp END ASC NULLS LAST,
  CASE WHEN $12::text = 'outside_temp' AND $13::text = 'desc' THEN outside_temp END DESC NULLS LAST,
  CASE WHEN $12::text = 'speed_avg' AND $13::text = 'asc' THEN speed_avg END ASC NULLS LAST,
  CASE WHEN $12::text = 'speed_avg' AND $13::text = 'desc' THEN speed_avg END DESC NULLS LAST,
  CASE WHEN $12::text = 'speed_max' AND $13::text = 'asc' THEN speed_max END ASC NULLS LAST,
  CASE WHEN $12::text = 'speed_max' AND $13::text = 'desc' THEN speed_max END DESC NULLS LAST,
  CASE WHEN $12::text = 'power_max' AND $13::text = 'asc' THEN power_max END ASC NULLS LAST,
  CASE WHEN $12::text = 'power_max' AND $13::text = 'desc' THEN power_max END DESC NULLS LAST,
  CASE WHEN $12::text = 'has_reduced_range' AND $13::text = 'asc' THEN has_reduced_range END ASC NULLS LAST,
  CASE WHEN $12::text = 'has_reduced_range' AND $13::text = 'desc' THEN has_reduced_range END DESC NULLS LAST,
  CASE WHEN $12::text = 'efficiency' AND $13::text = 'asc' THEN efficiency END ASC NULLS LAST,
  CASE WHEN $12::text = 'efficiency' AND $13::text = 'desc' THEN efficiency END DESC NULLS LAST,
  CASE WHEN $12::text = 'consumption_kwh' AND $13::text = 'asc' THEN consumption_kwh END ASC NULLS LAST,
  CASE WHEN $12::text = 'consumption_kwh' AND $13::text = 'desc' THEN consumption_kwh END DESC NULLS LAST,
  CASE WHEN $12::text = 'consumption_wh_per_distance' AND $13::text = 'asc' THEN consumption_wh_per_distance END ASC NULLS LAST,
  CASE WHEN $12::text = 'consumption_wh_per_distance' AND $13::text = 'desc' THEN consumption_wh_per_distance END DESC NULLS LAST,
  drive_id DESC
