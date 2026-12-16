# Upstream Grafana Dashboard SQL Reference


## overview.json

### Battery Level
```sql
(SELECT battery_level, date
FROM positions
WHERE car_id = $car_id and ideal_battery_range_km is not null
ORDER BY date DESC
LIMIT 1)
UNION
SELECT battery_level, date
FROM charges c
JOIN charging_processes p ON p.id = c.charging_process_id
WHERE $__timeFilter(date) AND p.car_id = $car_id
ORDER BY date DESC
LIMIT 1
```

### Battery Level
```sql
SELECT
  0 as lowest,
  10 as low,
  20 as mid,
  CASE WHEN lfp_battery THEN 101 ELSE 81 END as high,
  CASE WHEN lfp_battery THEN 101 ELSE 91 END as highest
from cars inner join car_settings on cars.settings_id = car_settings.id
where cars.id = $car_id
```

### AC Input Voltage
```sql
WITH charging_process AS (
  SELECT id, end_date
  FROM charging_processes
  WHERE car_id = $car_id
  ORDER BY start_date DESC
  LIMIT 1
)
SELECT
  $__time(date),
  CASE WHEN charging_process.end_date IS NULL THEN
    CASE WHEN c.fast_charger_present IS NOT TRUE THEN c.charger_voltage END
    ELSE 0
  END AS "AC Input Voltage [V]"
FROM charges c, charging_process
WHERE charging_process.id = charging_process_id
ORDER BY date DESC
LIMIT 1;
```

### Charging Power
```sql
WITH charging_process AS (
  SELECT id, end_date
  FROM charging_processes
  WHERE car_id = $car_id
  ORDER BY start_date DESC
  LIMIT 1
)
SELECT
  $__time(date),
  CASE WHEN charging_process.end_date IS NULL THEN charger_power
       ELSE 0
  END AS "Power [kW]"
FROM charges, charging_process
WHERE charging_process.id = charging_process_id
ORDER BY date DESC
LIMIT 1;
```

### Charging Power
```sql
SELECT
  CASE WHEN lfp_battery THEN 170 ELSE 250 END as max_charging_kw
from cars inner join car_settings on cars.settings_id = car_settings.id
where cars.id = $car_id
```

### Charge Level
```sql
SELECT $__time(date), battery_level AS "SOC"
FROM (
	SELECT battery_level, date
	FROM positions
	WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND $__timeFilter(date)
	UNION ALL
	SELECT battery_level, date
	FROM charges c 
  JOIN charging_processes p ON p.id = c.charging_process_id
	WHERE $__timeFilter(date) AND p.car_id = $car_id) AS data
ORDER BY date ASC;
```

### Ø Consumption (net)
```sql
SELECT
  sum((start_${preferred_range}_range_km - end_${preferred_range}_range_km) * car.efficiency * 1000) / 
  convert_km(sum(distance)::numeric, '$length_unit') as "consumption_$length_unit"
FROM drives
JOIN cars car ON car.id = car_id
WHERE $__timeFilter(start_date) AND car_id = $car_id
```

### Ø Consumption (gross)
```sql
WITH d AS (
	SELECT
		c.car_id,
		lag(end_${preferred_range}_range_km) OVER (ORDER BY start_date) - start_${preferred_range}_range_km AS range_loss,
		p.odometer - lag(p.odometer) OVER (ORDER BY start_date) AS distance
	FROM charging_processes c
	LEFT JOIN positions p ON p.id = c.position_id 
	WHERE
	  end_date IS NOT NULL AND
	  c.car_id = $car_id AND
	  $__timeFilter(start_date)
	ORDER BY start_date
),

range_loss_between_charges AS (
  SELECT sum(range_loss) AS range_loss
  FROM d
  WHERE distance >= 0 AND range_loss >= 0
  GROUP BY car_id
),

charge_dates AS (
	SELECT
		min(start_date) as first_charge,
		max(end_date) as last_charge
	FROM
		charging_processes
	WHERE
		end_date IS NOT NULL
		AND car_id = $car_id
		AND $__timeFilter(start_date)
),

range_loss_before_first_charge AS (
	SELECT
		max(${preferred_range}_battery_range_km) - min(${preferred_range}_battery_range_km) AS range_loss
	FROM positions, charge_dates
	WHERE
		car_id = $car_id
		AND $__timeFilter(date)
		AND ((select first_charge from charge_dates) is null OR date < (select first_charge from charge_dates))
),

range_loss_after_last_charge AS (
	SELECT
		max(${preferred_range}_battery_range_km) - min(${preferred_range}_battery_range_km) AS range_loss
	FROM positions, charge_dates
	WHERE
		car_id = $car_id
		AND $__timeFilter(date)
		AND date > (select last_charge from charge_dates)	
),

total_range_loss AS (
  SELECT sum(range_loss) as range_loss
  FROM (
    SELECT range_loss FROM range_loss_between_charges
    UNION ALL
    SELECT range_loss FROM range_loss_before_first_charge
    UNION ALL
    SELECT range_loss FROM range_loss_after_last_charge
  ) r
),

distance AS (
  SELECT max(odometer) - min(odometer) as distance
  FROM positions
  WHERE car_id = $car_id AND $__timeFilter(date)
)

SELECT 
  NULLIF(range_loss, 0) * (c.efficiency * 1000) / convert_km(NULLIF(distance::numeric, 0), '$length_unit') as "consumption_$length_unit"
FROM total_range_loss, distance
LEFT JOIN cars c ON c.id = $car_id
```

### Total Distance logged
```sql
SELECT
  convert_km(sum(distance)::numeric, '$length_unit') AS distance_$length_unit
FROM drives
WHERE $__timeFilter(start_date) AND car_id = $car_id
```

### Range
```sql
SELECT $__time(date), range as "range_$length_unit"
FROM (
	(SELECT date, convert_km(${preferred_range}_battery_range_km, '$length_unit') AS range
	FROM positions
	WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL
  ORDER BY date DESC
	LIMIT 1)
	UNION ALL
	(SELECT date, convert_km(${preferred_range}_battery_range_km, '$length_unit') AS range
	FROM charges c
	JOIN charging_processes p ON p.id = c.charging_process_id
	WHERE p.car_id = $car_id
	ORDER BY date DESC
	LIMIT 1)
) AS data
ORDER BY date DESC
LIMIT 1;
```

### Firmware
```sql
select split_part(version, ' ', 1) as version 
from updates 
where car_id = $car_id 
order by start_date desc 
limit 1
```

### Odometer
```sql
select $__time(date), convert_km(odometer::numeric, '$length_unit')  as "odometer_$length_unit"
from positions 
where car_id = $car_id and ideal_battery_range_km is not null
order by date desc 
limit 1;
```

### Charging Details
```sql
SELECT
  $__time(date),
  charger_power,
  (case when battery_heater_on then 1 when battery_heater then 1 else 0 end) as battery_heater,
  CASE WHEN c.fast_charger_present IS NOT TRUE THEN c.charger_actual_current END AS charger_actual_current,
  c.charge_energy_added
FROM
  charges c
join
  charging_processes p ON p.id = c.charging_process_id 
WHERE
  $__timeFilter(date) and
  p.car_id = $car_id
ORDER BY
  date ASC
```

### Charging Details
```sql
SELECT
  $__time(date),
  CASE WHEN c.fast_charger_present IS NOT TRUE THEN c.charger_voltage END AS "AC Input Voltage [V]"
FROM
  charges c
join
  charging_processes p ON p.id = c.charging_process_id 
WHERE
  $__timeFilter(date) and
  p.car_id = $car_id
ORDER BY
  date ASC
```

### Driver Temp
```sql
SELECT
	$__time(date),
	convert_celsius(driver_temp_setting, '$temp_unit') as "Driver Temperature [°$temp_unit]",
	convert_celsius(inside_temp, '$temp_unit') AS "Inside Temperature [°$temp_unit]"
FROM positions
WHERE driver_temp_setting IS NOT NULL AND inside_temp IS NOT NULL AND ideal_battery_range_km IS NOT NULL AND car_id = $car_id AND date >= (TIMEZONE('UTC', NOW()) - INTERVAL '60m')
ORDER BY date DESC
LIMIT 1;
```

### Outside Temp
```sql
WITH last_position AS (
	SELECT date, convert_celsius(outside_temp, '$temp_unit') AS "Outside Temperature [°$temp_unit]"
	FROM positions
	WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND outside_temp IS NOT NULL AND date >= (TIMEZONE('UTC', NOW()) - INTERVAL '60m')
	ORDER BY date DESC
	LIMIT 1
),
last_charge AS (
	SELECT date, convert_celsius(outside_temp, '$temp_unit') AS "Outside Temperature [°$temp_unit]"
	FROM charges
	JOIN charging_processes ON charges.charging_process_id = charging_processes.id
	WHERE car_id = $car_id AND outside_temp IS NOT NULL AND date >= (TIMEZONE('UTC', NOW()) - INTERVAL '60m')
	ORDER BY date DESC
	LIMIT 1
)
SELECT * FROM last_position
UNION ALL
SELECT * FROM last_charge
ORDER BY date DESC
LIMIT 1;
```

### States
```sql
WITH states AS (
  SELECT
    unnest(ARRAY [start_date + interval '1 second', end_date]) AS date,
    unnest(ARRAY [2, 0]) AS state
  FROM charging_processes
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
  UNION
  SELECT
    unnest(ARRAY [start_date + interval '1 second', end_date]) AS date,
    unnest(ARRAY [1, 0]) AS state
  FROM drives
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
  UNION
  SELECT
    start_date AS date,
    CASE
      WHEN state = 'offline' THEN 3
      WHEN state = 'asleep' THEN 4
      WHEN state = 'online' THEN 5
    END AS state
  FROM states
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
  UNION
  SELECT
    unnest(ARRAY [start_date + interval '1 second', end_date]) AS date,
    unnest(ARRAY [6, 0]) AS state
  FROM updates
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
)
SELECT date AS "time", state
FROM states
WHERE 
  date IS NOT NULL AND
  ($__timeFrom() :: timestamp - interval '30 day') < date AND 
  date < ($__timeTo() :: timestamp + interval '30 day') 
ORDER BY date ASC, state ASC;
```


## drives.json

### Drive
```sql
WITH data AS (
  SELECT
    floor(extract(epoch FROM start_date)) * 1000 AS start_date_ts,
    ceil(extract(epoch FROM end_date)) * 1000 AS end_date_ts,
    car.id as car_id,
    CASE
      WHEN start_geofence.id IS NULL THEN CONCAT('new?lat=', start_position.latitude, '&lng=', start_position.longitude)
      WHEN start_geofence.id IS NOT NULL THEN CONCAT(start_geofence.id, '/edit')
    END as start_path,
    CASE
      WHEN end_geofence.id IS NULL THEN CONCAT('new?lat=', end_position.latitude, '&lng=', end_position.longitude)
      WHEN end_geofence.id IS NOT NULL THEN CONCAT(end_geofence.id, '/edit')
    END as end_path,
    TO_CHAR((duration_min * INTERVAL '1 minute'), 'HH24:MI') as duration_str,
    drives.id as drive_id,
    -- Columns
    start_date,
    COALESCE(start_geofence.name, CONCAT_WS(', ', COALESCE(start_address.name, nullif(CONCAT_WS(' ', start_address.road, start_address.house_number), '')), COALESCE(start_address.city, start_address.neighbourhood))) AS start_address,
    COALESCE(end_geofence.name, CONCAT_WS(', ', COALESCE(end_address.name, nullif(CONCAT_WS(' ', end_address.road, end_address.house_number), '')), COALESCE(end_address.city, end_address.neighbourhood))) AS end_address,
    duration_min,
    distance,
    start_position.battery_level as start_battery_level,
    end_position.battery_level as end_battery_level,
    start_${preferred_range}_range_km - end_${preferred_range}_range_km as range_diff,
    car.efficiency as car_efficiency,
    outside_temp_avg,
    distance / coalesce(NULLIF(duration_min, 0) * 60, extract(epoch from end_date - start_date)) * 3600 AS avg_speed,
    speed_max,
    power_max,
    ascent,
    descent
  FROM drives
  LEFT JOIN addresses start_address ON start_address_id = start_address.id
  LEFT JOIN addresses end_address ON end_address_id = end_address.id
  LEFT JOIN positions start_position ON start_position_id = start_position.id
  LEFT JOIN positions end_position ON end_position_id = end_position.id
  LEFT JOIN geofences start_geofence ON start_geofence_id = start_geofence.id
  LEFT JOIN geofences end_geofence ON end_geofence_id = end_geofence.id
  LEFT JOIN cars car ON car.id = drives.car_id
  WHERE $__timeFilter(start_date) AND drives.car_id = $car_id 
    AND convert_km(distance::numeric, '$length_unit') >= $min_dist 
    AND convert_km(distance::numeric, '$length_unit') / coalesce(NULLIF(duration_min, 0) * 60, extract(epoch from end_date - start_date)) * 3600 >= $min_speed 
    AND ('${geofence:pipe}' = '-1' OR start_geofence.id in ($geofence) OR end_geofence.id in ($geofence)) 
),

reduced_range_info as (

  select
    drive_id,
    case
        when sum(case when battery_level - usable_battery_level > 0 then 1 else 0 end)::numeric / count(*) > 0.25 then true
        else false
    end as reduced_range
  from positions p where $__timeFilter(date) AND car_id = $car_id and p.ideal_battery_range_km is not null group by p.drive_id  

)

SELECT
    start_date_ts,
    end_date_ts,
    car_id,
    start_path,
    end_path,
    duration_str,
    data.drive_id,
    -- Columns
    start_date,
    start_address,
    end_address,
    duration_min,
    convert_km(distance::numeric, '$length_unit') AS distance_$length_unit,
    start_battery_level as "% Start",
    end_battery_level as "% End",
    convert_celsius(outside_temp_avg, '$temp_unit') AS outside_temp_$temp_unit,
    convert_km(avg_speed::numeric, '$length_unit') AS speed_avg_$length_unit,
    convert_km(speed_max::numeric, '$length_unit') AS speed_max_$length_unit,
    power_max,
    reduced_range as has_reduced_range,
    CASE
      WHEN range_diff > 0 and 'by distance' = '$efficiency' THEN distance / range_diff
      WHEN 'slope-adjusted' = '$efficiency' THEN
        distance * car_efficiency -- Energy at 100% efficiency
        / nullif((
             (range_diff) * car_efficiency -- Actual Energy
             + 2100 * 0.85 * 9.81 * descent / 3600 / 1000 -- Potential energy recovered from descent
             - 2100 * 9.81 * ascent / 3600 / 1000 -- Potential energy for ascent
        ), 0)
      ELSE NULL
    END as efficiency,
    range_diff * car_efficiency as "consumption_kWh",
    range_diff * car_efficiency / convert_km(distance::numeric, '$length_unit') * 1000 as consumption_kWh_$length_unit
FROM data
  left join reduced_range_info on data.drive_id = reduced_range_info.drive_id
WHERE
    start_address ILIKE '%$location%' OR end_address ILIKE '%$location%'
ORDER BY data.drive_id DESC;
```

### Incomplete Drives 🛣️
```sql
SELECT id AS "Drive ID", start_date, end_date, distance, duration_min 
FROM drives 
WHERE car_id = $car_id AND end_date is null
ORDER BY start_date DESC
```


## trip.json

### Untitled
```sql
with unioned_positions as (

    -- fetch all positions based on start_date of drives so the map aligns with data shown in other panels
    select p.*
    from positions p
             inner join drives d on p.drive_id = d.id
    where p.car_id = $car_id and $__timeFilter(d.start_date)

    union all

    -- get all positions logged while not driving
    select *
    from positions p
    where p.car_id = $car_id and drive_id is null and $__timeFilter(date))

SELECT $__timeGroup(date, '5s')                AS time,
       avg(latitude)                           AS latitude,
       avg(longitude)                          AS longitude
from unioned_positions
GROUP BY 1
ORDER BY 1 ASC
```

### Untitled
```sql
SELECT convert_km((max(odometer) - min(odometer))::numeric, '$length_unit') as "distance_$length_unit"
FROM positions
WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL
and (drive_id in (select id from drives where $__timeFilter(start_date)) or drive_id is null and $__timeFilter(date))
ORDER BY 1
```

### Time spent
```sql
SELECT
	now() AS time,
	sum(extract(epoch FROM end_position.date - start_position.date)) as duration_sec,
	'driving' as metric
FROM
	drives
	JOIN positions start_position ON start_position_id = start_position.id
	JOIN positions end_position ON end_position_id = end_position.id
WHERE
	drives.car_id = $car_id
	AND $__timeFilter(start_date)
	AND end_date IS NOT NULL;
```

### Time spent
```sql
WITH charges_current AS (
  SELECT
		cp.id,
  	extract(epoch FROM LEAST(end_date, $__timeTo()) - GREATEST(start_date, $__timeFrom())) as duration_sec,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'charging (DC)'
				 ELSE 'charging (AC)'
		END AS current
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
	  AND cp.charge_energy_added > 0
  	AND ($__timeFilter(start_date) OR $__timeFilter(end_date))
  GROUP BY 1,2
),

charges_total AS (
  SELECT
  	sum(duration_sec) AS duration_sec,
  	current AS metric
  FROM charges_current
  GROUP BY 2
  ORDER BY metric
)

SELECT
	now() AS time,
	coalesce(duration_sec, 0) as duration_sec,
  metric
FROM
	charges_total;
```

### Untitled
```sql
SELECT
  convert_km(sum(end_position.odometer - start_position.odometer)::numeric, '$length_unit') / (sum(extract(epoch FROM end_position.date - start_position.date)) / 3600) as "speed_$length_unit"
FROM
	drives
	JOIN positions start_position ON start_position_id = start_position.id
	JOIN positions end_position ON end_position_id = end_position.id
WHERE
	drives.car_id = $car_id
	AND $__timeFilter(start_date)
	AND end_date IS NOT NULL;
```

### Untitled
```sql
WITH dc_charges AS (
  SELECT
		cp.id,
    extract(epoch FROM cp.end_date - cp.start_date) as duration_sec,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC'
				 ELSE 'AC'
		END AS current
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
	  AND cp.charge_energy_added > 0
    AND ($__timeFilter(start_date) OR $__timeFilter(end_date))
  GROUP BY 1,2
),

data AS (
  (
  SELECT
    sum(end_position.odometer - start_position.odometer) as distance, 
    sum(extract(epoch FROM end_position.date - start_position.date)) as duration_sec
  FROM
    drives
    JOIN positions start_position ON start_position_id = start_position.id
    JOIN positions end_position ON end_position_id = end_position.id
  WHERE
    drives.car_id = $car_id
    AND $__timeFilter(start_date)
  ) UNION ALL (
  SELECT
    NULL as distance,
    sum(duration_sec)
  FROM
    dc_charges
  WHERE
   current = 'DC'
  )
)

SELECT convert_km(sum(distance)::numeric, '$length_unit') / (sum(duration_sec) / 3600) as "speed_$length_unit"
from data
```

### Untitled
```sql
SELECT
  sum((start_${preferred_range}_range_km - end_${preferred_range}_range_km) * car.efficiency * 1000) / 
  convert_km(sum(distance)::numeric, '$length_unit') as "consumption_$length_unit"
FROM drives
JOIN cars car ON car.id = car_id
WHERE $__timeFilter(start_date) AND car_id = $car_id
```

### Untitled
```sql
-- Query shared between Charging Stats, Efficiency, Statistics & Trip Dashboards (with minor changes) - ensure to modify in all places when necessary

with drives_start_event as (

    select
        'drive_start' as event, start_date as date, start_${preferred_range}_range_km as range, start_km as odometer, car_id, distance is null as is_incomplete
    from drives
    where car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

drives_end_event as (

    select
        'drive_end' as event, case when end_date is null then start_date + interval '1 second' else end_date end as date, end_${preferred_range}_range_km as range, end_km as odometer, car_id, distance is null as is_incomplete
    from drives
    where car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

charging_processes_start_event as (

    select
        'charging_process_start' as event, start_date as date, start_${preferred_range}_range_km as range, p.odometer, cp.car_id, end_date is null as is_incomplete
    from charging_processes cp
        inner join positions p on cp.position_id = p.id
    where cp.car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

charging_processes_end_event as (

    select
        'charging_process_end' as event, case when end_date is null then start_date + interval '1 second' else end_date end as date, end_${preferred_range}_range_km as range, p.odometer, cp.car_id, end_date is null as is_incomplete
    from charging_processes cp
        inner join positions p on cp.position_id = p.id
    where cp.car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

positions as (

    select
        case
            when drive_id is not null and lead(drive_id) over w = drive_id then 'drive_start'
            else 'something'
        end as event,
        date, ${preferred_range}_battery_range_km as range, p.odometer, p.car_id, false as is_incomplete
    from positions p
    where ideal_battery_range_km is not null and car_id = $car_id and 48 > ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)
    and (drive_id in (select id from drives where $__timeFilter(start_date)) or drive_id is null and $__timeFilter(date))
    window w as (order by date)

),

combined as (

    select * from drives_start_event
    union all
    select * from drives_end_event
    union all
    select * from charging_processes_start_event
    union all
    select * from charging_processes_end_event
    union all
    select * from positions

),

final as (

    select
        car_id,
        case when is_incomplete then 0 else lead(odometer) over w - odometer end as distance,
        case when is_incomplete then 0 else case when event != 'drive_start' then greatest(range - lead(range) over w, 0) else range - lead(range) over w end end as range_loss
    from combined
    window w as (order by date asc)

)

select
    'Total Energy consumed (gross)' as metric,
    sum(range_loss) * c.efficiency as value,
    (sum(range_loss) * c.efficiency * 1000) / nullif(convert_km(sum(distance)::numeric, '$length_unit'), 0) as consumption_$length_unit
from final
    inner join cars c on car_id = c.id
group by c.efficiency
```

### Untitled
```sql
select sum(cost) as "Total Charging Cost" from charging_processes where $__timeFilter(end_date) AND car_id = $car_id;
```

### Untitled
```sql
WITH charges as (
  SELECT
    sum(cost) / nullif(sum(charge_energy_added), 0) as cost_per_kwh
  FROM charging_processes
  where car_id = $car_id and $__timeFilter(start_date)
),

mileage as (
  SELECT convert_km((max(odometer) - min(odometer))::numeric, '$length_unit') as distance
  FROM positions
  WHERE car_id = $car_id and ideal_battery_range_km IS NOT NULL
  and (drive_id in (select id from drives where $__timeFilter(start_date)) or drive_id is null and $__timeFilter(date))
)

select
  'Total Energy consumed (gross)' as metric, -- Hack required for Join Transformation
  cost_per_kwh / nullif(distance, 0) * 100 as cost_mileage
from mileage cross join charges
```

### Untitled
```sql
WITH charges_current AS (
  SELECT
		cp.id,
		cp.charge_energy_added as energy_added,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'Total Energy added (DC)'
				 ELSE 'Total Energy added (AC)'
		END AS metric
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
	  AND cp.charge_energy_added > 0
  	AND ($__timeFilter(start_date) OR $__timeFilter(end_date))
  GROUP BY 1,2
)

SELECT metric, sum(energy_added) AS energy_added
FROM charges_current
GROUP BY 1
ORDER BY 1 DESC;
```

### Untitled
```sql
WITH states AS (
  SELECT
    unnest(ARRAY [start_date + interval '1 second', end_date]) AS date,
    unnest(ARRAY [2, 0]) AS state
  FROM charging_processes
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
  UNION
  SELECT
    unnest(ARRAY [start_date + interval '1 second', end_date]) AS date,
    unnest(ARRAY [1, 0]) AS state
  FROM drives
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
  UNION
  SELECT
    start_date AS date,
    CASE
      WHEN state = 'offline' THEN 3
      WHEN state = 'asleep' THEN 4
      WHEN state = 'online' THEN 5
    END AS state
  FROM states
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
  UNION
  SELECT
    unnest(ARRAY [start_date + interval '1 second', end_date]) AS date,
    unnest(ARRAY [6, 0]) AS state
  FROM updates
  WHERE
    car_id = $car_id AND 
    ($__timeFrom() :: timestamp - interval '30 day') < start_date AND 
    (end_date < ($__timeTo() :: timestamp + interval '30 day') OR end_date IS NULL)
)
SELECT date AS "time", state
FROM states
WHERE 
  date IS NOT NULL AND
  ($__timeFrom() :: timestamp - interval '30 day') < date AND 
  date < ($__timeTo() :: timestamp + interval '30 day') 
ORDER BY date ASC, state ASC;
```

### Drives
```sql
WITH data AS (
  SELECT
    floor(extract(epoch FROM start_date)) * 1000 AS start_date_ts,
    ceil(extract(epoch FROM end_date)) * 1000 AS end_date_ts,
    car.id as car_id,
    CASE WHEN start_geofence.id IS NULL THEN CONCAT('new?lat=', start_position.latitude, '&lng=', start_position.longitude)
         WHEN start_geofence.id IS NOT NULL THEN CONCAT(start_geofence.id, '/edit')
    END as start_path,
    CASE WHEN end_geofence.id IS NULL THEN CONCAT('new?lat=', end_position.latitude, '&lng=', end_position.longitude)
         WHEN end_geofence.id IS NOT NULL THEN CONCAT(end_geofence.id, '/edit')
    END as end_path,
    TO_CHAR((duration_min * INTERVAL '1 minute'), 'HH24:MI') as duration_str,
    drives.id as drive_id,
    -- Columns
    start_date,
    COALESCE(start_geofence.name, CONCAT_WS(', ', COALESCE(start_address.name, nullif(CONCAT_WS(' ', start_address.road, start_address.house_number), '')), COALESCE(start_address.city, start_address.neighbourhood))) AS start_address,
    COALESCE(end_geofence.name, CONCAT_WS(', ', COALESCE(end_address.name, nullif(CONCAT_WS(' ', end_address.road, end_address.house_number), '')), COALESCE(end_address.city, end_address.neighbourhood))) AS end_address,
    duration_min,
    distance,
    start_position.usable_battery_level as start_usable_battery_level,
    start_position.battery_level as start_battery_level,
    end_position.usable_battery_level as end_usable_battery_level,
    end_position.battery_level as end_battery_level,
    start_position.battery_level != start_position.usable_battery_level OR end_position.battery_level != end_position.usable_battery_level  as reduced_range,
    duration_min > 1 AND distance > 1 AND ( 
      start_position.usable_battery_level IS NULL OR end_position.usable_battery_level IS NULL	OR
      (end_position.battery_level - end_position.usable_battery_level) = 0 
    ) as is_sufficiently_precise,
    start_${preferred_range}_range_km - end_${preferred_range}_range_km as range_diff,
    car.efficiency as car_efficiency,
    outside_temp_avg,
    distance / NULLIF(duration_min, 0) * 60 AS avg_speed
  FROM drives
  LEFT JOIN addresses start_address ON start_address_id = start_address.id
  LEFT JOIN addresses end_address ON end_address_id = end_address.id
  LEFT JOIN positions start_position ON start_position_id = start_position.id
  LEFT JOIN positions end_position ON end_position_id = end_position.id
  LEFT JOIN geofences start_geofence ON start_geofence_id = start_geofence.id
  LEFT JOIN geofences end_geofence ON end_geofence_id = end_geofence.id
  LEFT JOIN cars car ON car.id = drives.car_id
  WHERE $__timeFilter(start_date) AND drives.car_id = $car_id
  ORDER BY start_date DESC
)
SELECT
    start_date_ts,
    end_date_ts,
    car_id,
    start_path,
    end_path,
    duration_str,
    drive_id,
    -- Columns
    start_date,
    start_address,
    end_address,
    duration_min,
    convert_km(distance::numeric, '$length_unit') AS distance_$length_unit,
    start_battery_level as "% Start",
    end_battery_level as "% End",
    CASE WHEN is_sufficiently_precise THEN range_diff * car_efficiency / convert_km(distance::numeric, '$length_unit') * 1000
    END AS consumption_kWh_$length_unit
FROM data;
```

### Charges
```sql
WITH data AS (
    SELECT
        floor(extract(epoch FROM start_date)) * 1000 AS start_date_ts,
        ceil(extract(epoch FROM end_date)) * 1000 AS end_date_ts,
        start_date,
        end_date,
        CONCAT_WS(', ', COALESCE(addresses.name, CONCAT_WS(' ', addresses.road, addresses.house_number)), COALESCE(addresses.city, addresses.neighbourhood)) AS address,
        g.name as geofence_name,
        g.id as geofence_id,
        p.latitude,
        p.longitude,
        charge_energy_added,
        charge_energy_used,
        duration_min,
        start_battery_level,
        end_battery_level,
        end_${preferred_range}_range_km - start_${preferred_range}_range_km as range_added,
        outside_temp_avg,
        c.id,
        p.odometer - lag(p.odometer) OVER (ORDER BY start_date) AS distance,
        cars.efficiency,
        c.car_id,
        cost
    FROM
        charging_processes c
    LEFT JOIN positions p ON p.id = c.position_id
    LEFT JOIN cars ON cars.id = c.car_id
    LEFT JOIN addresses ON addresses.id = c.address_id
    LEFT JOIN geofences g ON g.id = geofence_id
WHERE 
    (charge_energy_added IS NULL OR charge_energy_added > 0) AND
    c.car_id = $car_id AND
    $__timeFilter(start_date)
ORDER BY
    start_date
)
SELECT
    start_date_ts,
    end_date_ts,
    CASE WHEN geofence_id IS NULL THEN CONCAT('new?lat=', latitude, '&lng=', longitude)
         WHEN geofence_id IS NOT NULL THEN CONCAT(geofence_id, '/edit')
    END as path,
    car_id,
    id,
    -- Columns
    start_date,
    COALESCE(geofence_name, address) as address,    
    duration_min,
    cost,
    charge_energy_added,
    charge_energy_used,
    charge_energy_added * 60 / NULLIF (duration_min, 0) AS charge_energy_added_per_hour,
    convert_km(range_added, '$length_unit') AS range_added_$length_unit,
    start_battery_level,
    end_battery_level
FROM
    data
WHERE
    (distance >= 0 OR distance IS NULL)
ORDER BY
  start_date DESC;
```

### Battery Level & Range
```sql
(
  SELECT $__timeGroup(date, '5s'), avg(battery_level) as battery_level, convert_km(avg(${preferred_range}_battery_range_km), '$length_unit') as range_${preferred_range}_${length_unit}
  FROM positions
  WHERE date BETWEEN ($__timeFrom()::timestamp - interval '1 day') AND ($__timeTo()::timestamp + interval '1 day') AND car_id = $car_id
  GROUP BY 1
) UNION ALL (
  SELECT $__timeGroup(date, '5s'), avg(battery_level) as battery_level, convert_km(avg(${preferred_range}_battery_range_km), '$length_unit') as range_${preferred_range}_${length_unit}
  FROM charges c
  LEFT JOIN charging_processes p ON c.charging_process_id = p.id
  WHERE date BETWEEN ($__timeFrom()::timestamp - interval '1 day') AND ($__timeTo()::timestamp + interval '1 day') AND p.car_id = $car_id
  GROUP BY 1
)
ORDER BY 1
```

### Elevation
```sql
SELECT
	$__timeGroup(date, '5s'),
	ROUND(convert_m(avg(elevation), '$alternative_length_unit')) AS elevation_${alternative_length_unit}
FROM
	positions
WHERE
 car_id = $car_id AND
 date BETWEEN ($__timeFrom()::timestamp - interval '1 day') AND ($__timeTo()::timestamp + interval '1 day')
GROUP BY
 1
ORDER BY
 1 ASC
```


## charges.json

### Charger type: $charge_type
```sql
WITH data AS (
    SELECT
        floor(extract(epoch FROM start_date)) * 1000 AS start_date_ts,
        ceil(extract(epoch FROM end_date)) * 1000 AS end_date_ts,
        start_date,
        end_date,
        CONCAT_WS(', ', COALESCE(addresses.name, nullif(CONCAT_WS(' ', addresses.road, addresses.house_number), '')), COALESCE(addresses.city, addresses.neighbourhood)) AS address,
        g.name as geofence_name,
        g.id as geofence_id,
        p.latitude,
        p.longitude,
        cp.charge_energy_added,
        cp.charge_energy_used,
        duration_min,
        start_battery_level,
        end_battery_level,
        end_${preferred_range}_range_km - start_${preferred_range}_range_km as range_added,
        outside_temp_avg,
        cp.id,
        p.odometer - lag(p.odometer) OVER (ORDER BY start_date) AS distance,
        cars.efficiency,
        cp.car_id,
        cost,
        max(c.charger_voltage) as max_charger_voltage,
        CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC' ELSE 'AC' END AS charge_type,
        p.odometer as odometer
    FROM
        charging_processes cp
	LEFT JOIN charges c ON cp.id = c.charging_process_id
    LEFT JOIN positions p ON p.id = cp.position_id
    LEFT JOIN cars ON cars.id = cp.car_id
    LEFT JOIN addresses ON addresses.id = cp.address_id
    LEFT JOIN geofences g ON g.id = geofence_id
    WHERE 
        cp.car_id = $car_id AND
        $__timeFilter(start_date) AND
        (cp.charge_energy_added IS NULL OR cp.charge_energy_added > 0) AND
        ('${geofence:pipe}' = '-1' OR geofence_id in ($geofence))
    GROUP BY 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19, p.odometer
    ORDER BY
        start_date
)
SELECT
    start_date_ts,
    end_date_ts,
    CASE WHEN geofence_id IS NULL THEN CONCAT('new?lat=', latitude, '&lng=', longitude)
         WHEN geofence_id IS NOT NULL THEN CONCAT(geofence_id, '/edit')
    END as path,
    car_id,
    id,
    -- Columns
    start_date,
    end_date,
    COALESCE(geofence_name, address) as address,    
    charge_type,
    duration_min,
    cost,
    cost / NULLIF(greatest(charge_energy_added, charge_energy_used), 0) as cost_per_kwh,
    charge_energy_added,
    greatest(charge_energy_used, charge_energy_added) as charge_energy_used,
    charge_energy_added / greatest(charge_energy_used, charge_energy_added) as charging_efficiency,
    convert_celsius(outside_temp_avg, '$temp_unit') AS outside_temp_avg_$temp_unit,
    charge_energy_added * 60 / NULLIF (duration_min, 0) AS charge_energy_added_per_hour,
    convert_km(range_added * 60 / NULLIF (duration_min, 0), '$length_unit') AS range_added_per_hour_$length_unit,
    convert_km(range_added, '$length_unit') AS range_added_$length_unit,
    start_battery_level,
    end_battery_level,
    convert_km(odometer::numeric, '$length_unit') AS odometer_$length_unit
 FROM
    data
WHERE
    (distance >= 0 OR distance IS NULL)
    AND duration_min >= '$min_duration_min'
    AND 
        CASE
            WHEN '$cost' !~ '^[0-9]+$' THEN TRUE 
            ELSE cost >= COALESCE(NULLIF('$cost', '')::NUMERIC, 0) 
        END
    AND charge_type = ANY(CASE WHEN array_to_string(ARRAY[$charge_type], ',') = 'DC' THEN ARRAY['DC'] WHEN array_to_string(ARRAY[$charge_type], ',') = 'AC' THEN ARRAY['AC'] ELSE ARRAY['DC', 'AC'] END)
    AND address ILIKE '%$location%'
ORDER BY
  start_date DESC;
```

### Incomplete Charges 🪫
```sql
SELECT
  cp.id AS "Charging Process ID",
  cp.start_date,
  cp.end_date,
  cp.charge_energy_added,
  cp.charge_energy_used,
  (
    SELECT c.battery_level
    FROM charges c
    WHERE c.charging_process_id = cp.id
    ORDER BY c.date ASC
    LIMIT 1
  ) AS start_battery_level,
  cp.end_battery_level,
  cp.duration_min
FROM charging_processes cp
WHERE cp.car_id = $car_id AND cp.end_date IS NULL
ORDER BY cp.start_date DESC
```


## charging-stats.json

### # of Charges
```sql
SELECT
	count(*)
FROM
	charging_processes cp
WHERE
	$__timeFilter(end_date)
	AND duration_min >= $min_duration
	AND car_id = $car_id
	AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence));
```

### Total Energy added
```sql
SELECT
	sum(charge_energy_added)
FROM
	charging_processes cp
WHERE
	$__timeFilter(end_date)
	AND duration_min >= $min_duration
	AND car_id = $car_id
	AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence));
```

### SuC Charging Cost
```sql
SELECT
	COALESCE(sum(cp.cost),0)
FROM
	charging_processes cp
LEFT JOIN
	addresses addr ON addr.id = cp.address_id
LEFT JOIN
	geofences geo ON geo.id = cp.geofence_id
JOIN LATERAL (
	SELECT
		NULLIF(mode() WITHIN GROUP (ORDER BY c.charger_phases), 0) AS charger_phases,
		mode() WITHIN GROUP (ORDER BY c.fast_charger_brand) AS fast_charger_brand
	FROM charges c
	WHERE c.charging_process_id = cp.id
	HAVING count(*) > 0
) s ON true
WHERE
	$__timeFilter(cp.end_date)
	AND s.charger_phases IS NULL
	AND (addr.name ILIKE '%supercharger%' OR geo.name ILIKE '%supercharger%' OR s.fast_charger_brand = 'Tesla')
	AND cp.cost IS NOT NULL
	AND cp.duration_min >= $min_duration
	AND cp.car_id = $car_id
	AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence));
```

### Total Charging Cost
```sql
SELECT
	sum(cost)
FROM
	charging_processes cp
WHERE
	$__timeFilter(end_date)
	AND duration_min >= $min_duration
	AND car_id = $car_id
	AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence));
```

### Ø Cost per 100 $length_unit
```sql
-- Query shared between Charging Stats, Efficiency, Statistics & Trip Dashboards (with minor changes) - ensure to modify in all places when necessary

with drives_start_event as (

    select
        'drive_start' as event, start_date as date, start_${preferred_range}_range_km as range, start_km as odometer, car_id, distance is null as is_incomplete
    from drives
    where car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

drives_end_event as (

    select
        'drive_end' as event, case when end_date is null then start_date + interval '1 second' else end_date end as date, end_${preferred_range}_range_km as range, end_km as odometer, car_id, distance is null as is_incomplete
    from drives
    where car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

charging_processes_start_event as (

    select
        'charging_process_start' as event, start_date as date, start_${preferred_range}_range_km as range, p.odometer, cp.car_id, end_date is null as is_incomplete
    from charging_processes cp
        inner join positions p on cp.position_id = p.id
    where cp.car_id = $car_id and $__timeFilter(end_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

charging_processes_end_event as (

    select
        'charging_process_end' as event, case when end_date is null then start_date + interval '1 second' else end_date end as date, end_${preferred_range}_range_km as range, p.odometer, cp.car_id, end_date is null as is_incomplete
    from charging_processes cp
        inner join positions p on cp.position_id = p.id
    where cp.car_id = $car_id and $__timeFilter(end_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

positions as (

    select
        case
            when drive_id is not null and lead(drive_id) over w = drive_id then 'drive_start'
            else 'something'
        end as event,
        date, ${preferred_range}_battery_range_km as range, p.odometer, p.car_id, false as is_incomplete
    from positions p
    where ideal_battery_range_km is not null and car_id = $car_id and 48 > ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)
    and (drive_id in (select id from drives where $__timeFilter(start_date)) or drive_id is null and $__timeFilter(date))
    window w as (order by date)

),

combined as (

    select * from drives_start_event
    union all
    select * from drives_end_event
    union all
    select * from charging_processes_start_event
    union all
    select * from charging_processes_end_event
    union all
    select * from positions

),

final as (

    select
        car_id,
        case when is_incomplete then 0 else lead(odometer) over w - odometer end as distance,
        case when is_incomplete then 0 else case when event != 'drive_start' then greatest(range - lead(range) over w, 0) else range - lead(range) over w end end as range_loss
    from combined
    window w as (order by date asc)

),

derived as (

  select
    convert_km(sum(distance)::numeric, '$length_unit') as distance,
    sum(range_loss) * c.efficiency as consumption
  from final
    inner join cars c on car_id = c.id
  group by c.efficiency

),

charges as (

  SELECT
    sum(cost) / sum(charge_energy_added) as cost_per_kwh
  FROM charging_processes cp
  where cp.car_id = $car_id and $__timeFilter(end_date)
    and ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))

)

select
  consumption / distance * 100 * cost_per_kwh as cost_mileage
from derived cross join charges
```

### Ø Cost per kWh
```sql
SELECT 
  sum(cost) / sum(greatest(charge_energy_added, charge_energy_used))
FROM charging_processes cp
  WHERE $__timeFilter(end_date) AND duration_min >= $min_duration AND car_id = $car_id
    AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
```

### Ø Cost per kWh DC
```sql
WITH data AS (
  SELECT
		cp.id,
    cp.cost,
    cp.charge_energy_added,
    cp.charge_energy_used,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC'
				 ELSE 'AC'
		END AS current
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
    AND duration_min >= $min_duration
	  AND $__timeFilter(end_date)
    AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
  GROUP BY 1
)

SELECT 
  sum(cost) / sum(greatest(charge_energy_added, charge_energy_used))
FROM data
  WHERE current = 'DC'
```

### Ø Cost per kWh AC
```sql
WITH data AS (
  SELECT
		cp.id,
    cp.cost,
    cp.charge_energy_added,
    cp.charge_energy_used,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC'
				 ELSE 'AC'
		END AS current
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
    AND duration_min >= $min_duration
	  AND $__timeFilter(end_date)
    AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
  GROUP BY 1
)

SELECT 
  sum(cost) / sum(greatest(charge_energy_added, charge_energy_used))
FROM data
  WHERE current = 'AC'
```

### Charge Heatmap
```sql
SELECT
	$__time(end_date),
	start_battery_level,
	end_battery_level
FROM
	charging_processes cp
WHERE
	$__timeFilter(end_date)
	AND duration_min >= $min_duration 
	AND car_id = $car_id
	AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
ORDER BY
	end_date;
```

### Charge Delta
```sql
WITH charges AS (
	SELECT
		end_date,
		start_battery_level,
		end_battery_level,
		p.odometer,
		COALESCE(
			LAG(p.odometer) OVER (
				ORDER BY cp.end_date
			),
			p.odometer
		) as odometer_prev
	FROM
		charging_processes cp
	JOIN positions p
	ON p.id = cp.position_id
	WHERE
		$__timeFilter(cp.end_date)
		AND cp.duration_min >= $min_duration
		AND cp.car_id = $car_id
		AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
)
SELECT
	MIN(end_date) as time,
	MIN(start_battery_level) as "Start SOC",
	MAX(end_battery_level) as "End SOC"
FROM charges
GROUP BY
	CASE WHEN odometer - odometer_prev < 2 THEN odometer_prev ELSE odometer END
ORDER BY
	time;
```

### Charge Delta
```sql
SELECT
  20 as lower,
  CASE WHEN lfp_battery THEN 100 ELSE 80 END as upper
from cars inner join car_settings on cars.settings_id = car_settings.id
where cars.id = $car_id
```

### AC/DC - Energy Used
```sql
WITH data AS (
  SELECT
		cp.id,
		cp.charge_energy_added,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC'
				 ELSE 'AC'
		END AS current,
		cp.charge_energy_used
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
	  AND duration_min >= $min_duration
	  AND $__timeFilter(end_date)
    AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
  GROUP BY 1,2
)
SELECT
	now() AS time,
	SUM(GREATEST(charge_energy_added, charge_energy_used)) AS value,
	current AS metric
FROM data
GROUP BY 3
ORDER BY metric DESC;
```

### Charging heat map by kWh
```sql
WITH charge_data AS (
SELECT COALESCE(geofence.name, CONCAT_WS(', ', COALESCE(address.name, nullif(CONCAT_WS(' ', address.road, address.house_number), '')), COALESCE(address.city, address.neighbourhood))) AS loc_nm
, AVG(position.latitude) AS latitude
, AVG(position.longitude) AS longitude
, sum(charge.charge_energy_added) AS chg_total
, count(*) as charges
FROM charging_processes charge
LEFT JOIN addresses address ON charge.address_id = address.id
LEFT JOIN positions position ON charge.position_id = position.id
LEFT JOIN geofences geofence ON charge.geofence_id = geofence.id
WHERE $__timeFilter(charge.end_date)
AND charge.duration_min >= $min_duration
AND charge.car_id = $car_id
AND ('${geofence:pipe}' = '-1' OR charge.geofence_id in ($geofence))
GROUP BY COALESCE(geofence.name, CONCAT_WS(', ', COALESCE(address.name, nullif(CONCAT_WS(' ', address.road, address.house_number), '')), COALESCE(address.city, address.neighbourhood)))
) 
SELECT loc_nm
	,latitude
	,longitude
	,chg_total
	,chg_total * 1.0 / (SELECT sum(chg_total) FROM charge_data) * 100   AS pct
	,charges
FROM charge_data
```

### AC/DC - Duration
```sql
WITH data AS (
  SELECT
		cp.id,
		cp.duration_min,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC'
				 ELSE 'AC'
		END AS current
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
	  AND cp.duration_min >= $min_duration
	  AND $__timeFilter(end_date)
    AND ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
  GROUP BY 1,2
)
SELECT
	now() AS time,
	sum(duration_min) * 60 AS value,
	current AS metric
FROM data
GROUP BY 3
ORDER BY metric DESC;
```

### DC Charging Curve
```sql
SELECT
  c.battery_level as "SoC",
  round(avg(c.charger_power), 0) as "Power",
  c.charging_process_id as "charging_process_id",
  p.start_date as "start_date",
  p.end_date as "end_date",
  COALESCE(g.name, a.name) || ' ' || to_char(timezone('$__timezone', timezone('UTC', c.date)), 'YYYY-MM-dd') as "Charge"
FROM
  charges c
JOIN charging_processes p ON p.id = c.charging_process_id 
JOIN addresses a ON a.id = p.address_id
LEFT JOIN geofences g ON g.id = p.geofence_id
WHERE
  $__timeFilter(date)
 AND p.car_id = $car_id
 AND charger_power > 0
 AND c.fast_charger_present
 AND ('${geofence:pipe}' = '-1' OR p.geofence_id in ($geofence))
GROUP BY c.battery_level, c.charging_process_id, a.name, g.name, p,start_date, p.end_date, to_char(timezone('$__timezone', timezone('UTC', c.date)), 'YYYY-MM-dd')
```

### DC Charging Curve
```sql
SELECT
  c.battery_level as "SoC",
  PERCENTILE_CONT(0.5) WITHIN GROUP(ORDER BY charger_power) as "Power"
FROM
  charges c
join
  charging_processes p ON p.id = c.charging_process_id 
WHERE
  $__timeFilter(date)
 AND p.car_id = $car_id
 AND charger_power > 0
 AND c.fast_charger_present
 AND ('${geofence:pipe}' = '-1' OR p.geofence_id in ($geofence))
GROUP BY battery_level
```

### Charge Stats
```sql
with data as (

    select id, end_battery_level, end_date, 'Charging Process' as activity
    from charging_processes cp
    where cp.car_id = $car_id and $__timeFilter(cp.end_date) and duration_min >= $min_duration
      and ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
    
    union all
    
    select d.id, p.battery_level as end_battery_level, end_date, 'Drive' as activity
    from drives d
        inner join positions p on d.end_position_id = p.id
    where d.car_id = $car_id and $__timeFilter(d.end_date)

),

flag_consecutive_charges as (

    select *, lead(activity) over (order by end_date) as next_activity from data

)

SELECT
    ROUND(end_battery_level / 5, 0) * 5 AS SOC,
    count(*) AS n
FROM
    flag_consecutive_charges
where
    activity = 'Charging Process' and (next_activity != 'Charging Process' or next_activity is null)
GROUP BY
    ROUND(end_battery_level / 5, 0) * 5
ORDER BY
    SOC DESC
```

### Charge Stats
```sql
SELECT
  CASE WHEN lfp_battery THEN 100 ELSE 81 END as high,
  CASE WHEN lfp_battery THEN 100 ELSE 91 END as highest
from cars inner join car_settings on cars.settings_id = car_settings.id
where cars.id = $car_id
```

### Discharge Stats
```sql
with data as (

    select id, start_battery_level, end_date, 'Charging Process' as activity
    from charging_processes cp
    where cp.car_id = $car_id and $__timeFilter(cp.end_date) and duration_min >= $min_duration
      and ('${geofence:pipe}' = '-1' OR cp.geofence_id in ($geofence))
    
    union all
    
    select d.id, p.battery_level as start_battery_level, end_date, 'Drive' as activity
    from drives d
        inner join positions p on d.start_position_id = p.id
    where d.car_id = $car_id and $__timeFilter(d.end_date)

),

flag_consecutive_charges as (

    select *, lag(activity) over (order by end_date) as previous_activity from data

)

SELECT
    ROUND(start_battery_level / 5, 0) * 5 AS SOC,
    count(*) AS n
FROM
    flag_consecutive_charges
where
    activity = 'Charging Process' and (previous_activity != 'Charging Process' or previous_activity is null)
GROUP BY
    ROUND(start_battery_level / 5, 0) * 5
ORDER BY
    SOC DESC
```

### Top Charging Stations (Charged)
```sql
SELECT
	COALESCE(geofence.name, CONCAT_WS(', ', COALESCE(address.name, nullif(CONCAT_WS(' ', address.road, address.house_number), '')), COALESCE(address.city, address.neighbourhood))) AS location,
  sum(charge_energy_added) as charge_energy_added
FROM
	charging_processes c
LEFT JOIN addresses address ON c.address_id = address.id
LEFT JOIN geofences geofence ON geofence_id = geofence.id
WHERE
	$__timeFilter(end_date)
	AND duration_min >= $min_duration
	AND car_id = $car_id
	AND ('${geofence:pipe}' = '-1' OR c.geofence_id in ($geofence))
GROUP BY
	1
ORDER BY
	SUM(charge_energy_added) DESC
LIMIT 17;
```

### Top Charging Stations (Cost)
```sql
SELECT
	COALESCE(geofence.name, CONCAT_WS(', ', COALESCE(address.name, CONCAT_WS(' ', address.road, address.house_number)), COALESCE(address.city, address.neighbourhood))) AS location,
	sum(cost) as cost
FROM
	charging_processes c
	LEFT JOIN addresses address ON c.address_id = address.id
	LEFT JOIN geofences geofence ON geofence_id = geofence.id
WHERE
  $__timeFilter(end_date) AND
	duration_min >= $min_duration AND
	car_id = $car_id AND
	COST IS NOT NULL AND
	('${geofence:pipe}' = '-1' OR c.geofence_id in ($geofence))
GROUP BY
	1
ORDER BY
	2 DESC NULLS LAST
LIMIT 17;
```


## battery-health.json

### Battery Capacity
```sql
SELECT  
  ('$aux'::json ->> 'UsableNew')::float as "Usable (new)", 
  ('$aux'::json ->> 'CurrentCapacity')::float as "Usable (now)",
  ('$aux'::json ->> 'CurrentCapacity')::float - ('$aux'::json ->> 'UsableNew')::float as "Difference"
```

### Ranges [$preferred_range]
```sql
SELECT  
  ('$aux'::json ->> 'MaxRangeNew')::float as "maxrange_$length_unit",
  ('$aux'::json ->> 'CurrentRange')::float  as "currentrange_$length_unit",
  ('$aux'::json ->> 'MaxRangeNew')::float - ('$aux'::json ->> 'CurrentRange')::float as "range_lost_$length_unit"
```

### Drive Stats
```sql
select ROUND(convert_km(sum(distance)::numeric, '$length_unit'),0)|| ' $length_unit' as "Logged"
from drives 
where car_id = $car_id;
```

### Drive Stats
```sql
SELECT ROUND(convert_km((max(end_km) - min(start_km))::numeric, '$length_unit'),0)|| ' $length_unit' as "Mileage"
FROM drives WHERE car_id = $car_id;
```

### Drive Stats
```sql
SELECT ROUND(convert_km(max(end_km)::numeric, '$length_unit'),0) || ' $length_unit' as "Odometer"
FROM drives WHERE car_id =  $car_id;
```

### Drive Stats
```sql
SELECT (
 (SELECT ROUND(convert_km((max(end_km) - min(start_km))::numeric, '$length_unit'),0) FROM drives WHERE car_id = $car_id) - 
 (SELECT ROUND(convert_km(sum(distance)::numeric, '$length_unit'),0) from drives where car_id = $car_id) || ' $length_unit'
)
AS "Data lost (not logged)"
```

### AC/DC - Energy Used
```sql
WITH data AS (
  SELECT
		cp.id,
		cp.charge_energy_added,
		CASE WHEN NULLIF(mode() within group (order by charger_phases),0) is null THEN 'DC'
				 ELSE 'AC'
		END AS current,
		cp.charge_energy_used
	FROM charging_processes cp
  RIGHT JOIN charges ON cp.id = charges.charging_process_id
  WHERE
	  cp.car_id = $car_id
	  AND cp.charge_energy_added > 0.01
  GROUP BY 1,2
)
SELECT
	now() AS time,
	SUM(GREATEST(charge_energy_added, charge_energy_used)) AS value,
	current AS metric
FROM data
GROUP BY 3
ORDER BY metric DESC;
```

### Estimated Degradation
```sql
SELECT GREATEST(0, 100.0 - (('$aux'::json ->> 'CurrentCapacity')::float * 100.0 / ('$aux'::json ->> 'UsableNew')::float))
WHERE ('$aux'::json ->> 'UsableNew') IS NOT NULL
```

### Battery Health
```sql
SELECT  
  LEAST(100, (100 - GREATEST(0, 100.0 - (('$aux'::json ->> 'CurrentCapacity')::float * 100.0 / ('$aux'::json ->> 'UsableNew')::float)))) as "Battery Health (%)"
WHERE ('$aux'::json ->> 'UsableNew') IS NOT NULL
```

### Charging Stats
```sql
SELECT
	COUNT(*) AS "# of Charges"
FROM
	charging_processes
WHERE
	car_id = $car_id AND charge_energy_added > 0.01
```

### Charging Stats
```sql
SELECT
	floor(sum(charge_energy_added) / ('$aux'::json ->> 'UsableNew')::float) AS "# of Charging cycles"
FROM charging_processes WHERE car_id = $car_id AND charge_energy_added > 0.01
```

### Charging Stats
```sql
SELECT
	sum(charge_energy_added) as "Total Energy added"
FROM
	charging_processes
WHERE
	car_id = $car_id AND charge_energy_added > 0.01
```

### Charging Stats
```sql
SELECT
	SUM(greatest(charge_energy_added, charge_energy_used)) AS "Total Energy used"
FROM
	charging_processes
WHERE
	car_id = $car_id AND charge_energy_added > 0.01
```

### Charging Stats
```sql
SELECT
	SUM(charge_energy_added) / SUM(greatest(charge_energy_added, charge_energy_used)) AS "Charging Efficiency"
FROM
	charging_processes
WHERE
	car_id = $car_id AND charge_energy_added > 0.01
```

### Current SOC
```sql
SELECT * FROM ((SELECT usable_battery_level, date
FROM positions
WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND usable_battery_level IS NOT NULL
ORDER BY date DESC
LIMIT 1)
UNION ALL
(SELECT c.usable_battery_level, date
FROM charges c
JOIN charging_processes p ON p.id = c.charging_process_id
WHERE p.car_id = $car_id AND c.usable_battery_level IS NOT NULL
ORDER BY date DESC
LIMIT 1)) AS last_usable_battery_level ORDER BY date DESC LIMIT 1
```

### Current SOC
```sql
SELECT
  0 as lowest,
  20 as lower,
  CASE WHEN lfp_battery THEN 100 ELSE 81 END as upper
from cars inner join car_settings on cars.settings_id = car_settings.id
where cars.id = $car_id
```

### Efficiency
```sql
SELECT ('$aux'::json ->> 'RatedEfficiency')::float * 10 / convert_km(1, '$length_unit') AS efficiency_$length_unit
```

### Current Stored Energy
```sql
SELECT * FROM ((SELECT usable_battery_level * ('$aux'::json ->> 'CurrentCapacity')::float / 100 as kWh, date, ('$aux'::json ->> 'CurrentCapacity')::float as Total
FROM positions
WHERE car_id = $car_id AND ideal_battery_range_km IS NOT NULL AND usable_battery_level IS NOT NULL
ORDER BY date DESC
LIMIT 1)
UNION ALL
(SELECT c.usable_battery_level * ('$aux'::json ->> 'CurrentCapacity')::float / 100 as kWh, date, ('$aux'::json ->> 'CurrentCapacity')::float as Total
FROM charges c
JOIN charging_processes p ON p.id = c.charging_process_id
WHERE p.car_id = $car_id  AND c.usable_battery_level IS NOT NULL
ORDER BY date DESC
LIMIT 1)) AS last_usable_battery_level ORDER BY date DESC LIMIT 1
```

### Battery Capacity by Mileage
```sql
SELECT convert_km(AVG(p.odometer)::numeric,'$length_unit') AS "Odometer", 
	AVG(c.rated_battery_range_km * ('$aux'::json ->> 'RatedEfficiency')::float / c.usable_battery_level) AS "kWh",
	AVG(c.rated_battery_range_km * ('$aux'::json ->> 'RatedEfficiency')::float / c.usable_battery_level) * 100 / ('$aux'::json ->> 'UsableNew')::float AS "% of Usable (new)",
	--MAX(cp.id) AS id,
	to_char(timezone('$__timezone', timezone('UTC', cp.end_date)), 'YYYY-MM-dd') AS "Date"
	FROM charging_processes cp
		JOIN (SELECT charging_process_id, MAX(date) as date	FROM charges WHERE usable_battery_level > 0 GROUP BY charging_process_id) AS last_charges	ON cp.id = last_charges.charging_process_id
		INNER JOIN charges c
		ON c.charging_process_id = cp.id AND c.date = last_charges.date
		INNER JOIN positions p ON p.id = cp.position_id
	WHERE cp.car_id = $car_id
		AND cp.end_date IS NOT NULL
		AND cp.charge_energy_added >= ('$aux'::json ->> 'RatedEfficiency')::float
	GROUP BY 4
```

### Battery Capacity by Mileage
```sql
SELECT 
  ROUND(MIN(convert_km(p.odometer::numeric,'$length_unit')),0) AS "Odometer",
	ROUND(PERCENTILE_CONT(0.5) WITHIN GROUP(ORDER BY c.rated_battery_range_km * ('$aux'::json ->> 'RatedEfficiency')::float / c.usable_battery_level)::numeric,1) AS "kWh",
	to_char(timezone('$__timezone', timezone('UTC', cp.end_date)), 'YYYYMM') || CASE WHEN to_char(timezone('$__timezone', timezone('UTC', cp.end_date)), 'DD')::int <= 15 THEN '1' ELSE '2' END  AS Title
	FROM charging_processes cp
		JOIN (SELECT charging_process_id, MAX(date) as date	FROM charges WHERE usable_battery_level > 0 GROUP BY charging_process_id) AS last_charges	ON cp.id = last_charges.charging_process_id
		INNER JOIN charges c
		ON c.charging_process_id = cp.id AND c.date = last_charges.date
		INNER JOIN positions p ON p.id = cp.position_id
	WHERE cp.car_id = $car_id
		AND cp.end_date IS NOT NULL
		AND cp.charge_energy_added >= ('$aux'::json ->> 'RatedEfficiency')::float
	GROUP BY 3
```


## efficiency.json

### Current $preferred_range efficiency
```sql
SELECT 'Current Factor' AS metric, efficiency / convert_km(1, '$length_unit') * 1000 AS "c_efficiency_$length_unit"
FROM cars WHERE id = $car_id
```

### Charges
```sql
SELECT
  count(*) AS "Charges",
  sum(charge_energy_added) AS "Energy Added"
FROM charging_processes
WHERE car_id = $car_id
  AND $__timeFilter(start_date)
  AND charge_energy_added > 0
```

### Ø Consumption (net)
```sql
select 
  sum((start_${preferred_range}_range_km - end_${preferred_range}_range_km) * cars.efficiency) / convert_km(sum(distance)::numeric, '$length_unit') * 1000 AS "consumption_$length_unit"
from drives 
inner join cars on cars.id = car_id
where 
  distance is not null and
  start_${preferred_range}_range_km - end_${preferred_range}_range_km >= 0.1 and
  $__timeFilter(start_date) and
  car_id = $car_id
```

### Ø Consumption (gross)
```sql
-- Query shared between Charging Stats, Efficiency, Statistics & Trip Dashboards (with minor changes) - ensure to modify in all places when necessary

with drives_start_event as (

    select
        'drive_start' as event, start_date as date, start_${preferred_range}_range_km as range, start_km as odometer, car_id, distance is null as is_incomplete
    from drives
    where car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

drives_end_event as (

    select
        'drive_end' as event, case when end_date is null then start_date + interval '1 second' else end_date end as date, end_${preferred_range}_range_km as range, end_km as odometer, car_id, distance is null as is_incomplete
    from drives
    where car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

charging_processes_start_event as (

    select
        'charging_process_start' as event, start_date as date, start_${preferred_range}_range_km as range, p.odometer, cp.car_id, end_date is null as is_incomplete
    from charging_processes cp
        inner join positions p on cp.position_id = p.id
    where cp.car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

charging_processes_end_event as (

    select
        'charging_process_end' as event, case when end_date is null then start_date + interval '1 second' else end_date end as date, end_${preferred_range}_range_km as range, p.odometer, cp.car_id, end_date is null as is_incomplete
    from charging_processes cp
        inner join positions p on cp.position_id = p.id
    where cp.car_id = $car_id and $__timeFilter(start_date) and 48 <= ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)

),

positions as (

    select
        case
            when drive_id is not null and lead(drive_id) over w = drive_id then 'drive_start'
            else 'something'
        end as event,
        date, ${preferred_range}_battery_range_km as range, p.odometer, p.car_id, false as is_incomplete
    from positions p
    where ideal_battery_range_km is not null and car_id = $car_id and 48 > ((${__to:date:seconds} - ${__from:date:seconds})::numeric / 3600)
    and (drive_id in (select id from drives where $__timeFilter(start_date)) or drive_id is null and $__timeFilter(date))
    window w as (order by date)

),

combined as (

    select * from drives_start_event
    union all
    select * from drives_end_event
    union all
    select * from charging_processes_start_event
    union all
    select * from charging_processes_end_event
    union all
    select * from positions

),

final as (

    select
        car_id,
        case when is_incomplete then 0 else lead(odometer) over w - odometer end as distance,
        case when is_incomplete then 0 else case when event != 'drive_start' then greatest(range - lead(range) over w, 0) else range - lead(range) over w end end as range_loss
    from combined
    window w as (order by date asc)

)

select
    'Total Energy consumed (gross)' as metric,
    sum(range_loss) * c.efficiency as value,
    (sum(range_loss) * c.efficiency * 1000) / nullif(convert_km(sum(distance)::numeric, '$length_unit'), 0) as consumption_$length_unit
from final
    inner join cars c on car_id = c.id
group by c.efficiency
```

### Logged Distance
```sql
select convert_km(sum(distance)::numeric, '$length_unit') as "distance_$length_unit" 
from drives 
where car_id = $car_id and $__timeFilter(start_date);
```

### Temperature – Driving Efficiency
```sql
WITH t AS (
	SELECT
	  CASE WHEN '$temp_unit' = 'C' THEN ROUND(cast(outside_temp_avg AS numeric) / 5, 0) * 5 
			   WHEN '$temp_unit' = 'F' THEN ROUND(cast(convert_celsius(outside_temp_avg, '$temp_unit') AS numeric) / 10, 0) * 10
		END AS outside_temp,
		sum(start_ideal_range_km - end_ideal_range_km) AS total_ideal_range,
		sum(start_rated_range_km - end_rated_range_km) AS total_rated_range,
		sum(distance) AS total_distance,
		sum(duration_min) as duration,
		car_id
	FROM
		drives
	WHERE
		distance IS NOT NULL
		AND car_id = $car_id
		AND convert_km(distance::numeric, '$length_unit') >= $min_distance 
		AND $__timeFilter(start_date) 
		AND start_${preferred_range}_range_km - end_${preferred_range}_range_km > 0.1
	GROUP BY
		1,
		car_id
)

SELECT
	outside_temp as outside_temp_$temp_unit,
  total_distance / total_${preferred_range}_range AS efficiency,
	total_${preferred_range}_range * c.efficiency / nullif(convert_km(total_distance::numeric, '$length_unit'), 0) * 1000 AS consumption_$length_unit,
  convert_km(total_distance::numeric, '$length_unit') as total_distance_$length_unit,
	(convert_km(total_distance::numeric, '$length_unit') / duration) * 60 as avg_speed_$length_unit
FROM
	t
JOIN cars c ON t.car_id = c.id
WHERE outside_temp IS NOT NULL
order by 1 desc
```

### Efficiency Trend
```sql
WITH filtered_drives AS MATERIALIZED (
  SELECT
    d.start_date,
    d.start_${preferred_range}_range_km - d.end_${preferred_range}_range_km AS range_loss,
    d.distance,
    c.efficiency
  FROM drives d
  INNER JOIN cars c ON c.id = d.car_id
  WHERE
    d.distance IS NOT NULL AND
    d.start_${preferred_range}_range_km - d.end_${preferred_range}_range_km >= 0.1 AND
    $__timeFilter(d.start_date) AND
    convert_km(d.distance::numeric, '$length_unit') >= $min_distance AND
    d.car_id = $car_id
),
trend AS (
  SELECT
    $__timeGroupAlias(start_date, $__interval, NULL),
    sum(range_loss * efficiency) / nullif(convert_km(sum(distance)::numeric, '$length_unit'), 0) * 1000 AS "consumption_$length_unit"
  FROM filtered_drives
  GROUP BY 1
),
period_average AS (
  SELECT
    sum(range_loss * efficiency) / nullif(convert_km(sum(distance)::numeric, '$length_unit'), 0) * 1000 AS average
  FROM filtered_drives
)
SELECT
  trend.time,
  trend."consumption_$length_unit",
  period_average.average AS "period_average_$length_unit"
FROM trend
CROSS JOIN period_average
ORDER BY trend.time
```

### Consumption by Speed
```sql
WITH speed_buckets AS (
    SELECT
        car_id,
        FLOOR(
            convert_km(distance::numeric, '$length_unit') / NULLIF(duration_min, 0) * 60
            / CASE WHEN '$length_unit' = 'km' THEN 20 ELSE 10 END
        ) * CASE WHEN '$length_unit' = 'km' THEN 20 ELSE 10 END AS speed_bucket,
        start_${preferred_range}_range_km - end_${preferred_range}_range_km AS range_loss,
        distance,
        duration_min
    FROM drives
    WHERE distance IS NOT NULL
        AND car_id = $car_id
        AND convert_km(distance::numeric, '$length_unit') >= $min_distance
        AND $__timeFilter(start_date)
        AND start_${preferred_range}_range_km - end_${preferred_range}_range_km > 0.1
        AND duration_min > 0
),
speed_stats AS (
    SELECT
        sb.speed_bucket,
        sum(sb.range_loss * c.efficiency) / NULLIF(convert_km(sum(sb.distance)::numeric, '$length_unit'), 0) * 1000 AS consumption,
        convert_km(sum(sb.distance)::numeric, '$length_unit') AS total_distance,
        count(*) AS drives,
        sum(sb.range_loss * c.efficiency) AS energy_kwh
    FROM speed_buckets sb
    JOIN cars c ON c.id = sb.car_id
    WHERE sb.speed_bucket IS NOT NULL
    GROUP BY sb.speed_bucket, c.efficiency
)
SELECT
    speed_bucket AS speed_$length_unit,
    consumption AS consumption_$length_unit,
    total_distance AS total_distance_$length_unit,
    drives,
    energy_kwh
FROM speed_stats
ORDER BY speed_bucket
```

### Derived ideal efficiencies
```sql
SELECT
  round((charge_energy_added / NULLIF(end_ideal_range_km - start_ideal_range_km, 0))::numeric / convert_km(1, '$length_unit'), 3) * 1000 as "efficiency_$length_unit",
  count(*) as count
FROM
  charging_processes
WHERE 
  car_id = $car_id
  AND duration_min > 10
  AND end_battery_level <= 95
  AND start_ideal_range_km IS NOT NULL
  AND end_ideal_range_km IS NOT NULL
  AND charge_energy_added > 0
GROUP BY
  1
ORDER BY
  2 DESC
LIMIT 3
```

### Derived rated efficiencies
```sql
SELECT
  round((charge_energy_added / NULLIF(end_rated_range_km - start_rated_range_km, 0))::numeric / convert_km(1, '$length_unit'), 3) * 1000 as "efficiency_$length_unit",
	count(*) as count
FROM
  charging_processes
WHERE 
  car_id = $car_id
  AND duration_min > 10
  AND end_battery_level <= 95
  AND start_rated_range_km IS NOT NULL
  AND end_rated_range_km IS NOT NULL
  AND charge_energy_added > 0
GROUP BY
  1
ORDER BY
  2 DESC
LIMIT 3
```


## vampire-drain.json

### Vampire Drain
```sql
with merge as (
 SELECT 
    c.start_date AS start_date,
    c.end_date AS end_date,
    c.start_ideal_range_km AS start_ideal_range_km,
    c.end_ideal_range_km AS end_ideal_range_km,
    c.start_rated_range_km AS start_rated_range_km,
    c.end_rated_range_km AS end_rated_range_km,
    start_battery_level,
    end_battery_level,
    p.usable_battery_level AS start_usable_battery_level,
    NULL AS end_usable_battery_level,
    p.odometer AS start_km,
    p.odometer AS end_km
 FROM charging_processes c
 JOIN positions p ON c.position_id = p.id
 WHERE c.car_id = $car_id AND $__timeFilter(start_date)
 UNION
 SELECT 
    d.start_date AS start_date,
    d.end_date AS end_date,
    d.start_ideal_range_km AS start_ideal_range_km,
    d.end_ideal_range_km AS end_ideal_range_km,
    d.start_rated_range_km AS start_rated_range_km,
    d.end_rated_range_km AS end_rated_range_km,
    start_position.battery_level AS start_battery_level,
    end_position.battery_level AS end_battery_level,
    start_position.usable_battery_level AS start_usable_battery_level,
    end_position.usable_battery_level AS end_usable_battery_level,
    d.start_km AS start_km,
    d.end_km AS end_km
 FROM drives d
 JOIN positions start_position ON d.start_position_id = start_position.id
 JOIN positions end_position ON d.end_position_id = end_position.id
 WHERE d.car_id = $car_id AND $__timeFilter(start_date)
), 
v as (
 SELECT
    lag(t.end_date) OVER w AS start_date,
    t.start_date AS end_date,
    lag(t.end_${preferred_range}_range_km) OVER w AS start_range,
    t.start_${preferred_range}_range_km AS end_range,
    lag(t.end_km) OVER w AS start_km,
    t.start_km AS end_km,
    EXTRACT(EPOCH FROM (t.start_date - lag(t.end_date) OVER w)) AS duration,
    lag(t.end_battery_level) OVER w AS start_battery_level,
    lag(t.end_usable_battery_level) OVER w AS start_usable_battery_level,
		start_battery_level AS end_battery_level,
		start_usable_battery_level AS end_usable_battery_level,
		start_battery_level > COALESCE(start_usable_battery_level, start_battery_level) AS has_reduced_range
  FROM merge t
  WINDOW w AS (ORDER BY t.start_date ASC)
  ORDER BY start_date DESC
)

SELECT
  floor(extract(epoch FROM v.start_date)) * 1000 AS start_date_ts,
  ceil(extract(epoch FROM v.end_date)) * 1000 AS end_date_ts,
  -- Columns
  v.start_date,
  v.end_date,
  v.duration,
  coalesce(s_standby.sleep, 0) / v.duration as standby,
	-greatest(v.start_battery_level - v.end_battery_level, 0) as soc_diff,
	CASE WHEN has_reduced_range THEN 1 ELSE 0 END as has_reduced_range,
	convert_km(CASE WHEN has_reduced_range THEN NULL ELSE (v.start_range - v.end_range)::numeric END, '$length_unit') AS range_diff_$length_unit,
  CASE WHEN has_reduced_range THEN NULL ELSE (v.start_range - v.end_range) * c.efficiency END AS consumption,
  CASE WHEN has_reduced_range THEN NULL ELSE ((v.start_range - v.end_range) * c.efficiency) / (v.duration / 3600) * 1000 END as avg_power,
  convert_km(CASE WHEN has_reduced_range THEN NULL ELSE ((v.start_range - v.end_range) / (v.duration / 3600))::numeric END, '$length_unit') AS range_lost_per_hour_${length_unit}
FROM v,
  LATERAL (
    SELECT EXTRACT(EPOCH FROM sum(
      LEAST(s.end_date, v.end_date)
      - GREATEST(s.start_date, v.start_date)
    )) as sleep
    FROM states s
    WHERE
      state IN ('asleep', 'offline') AND
      s.start_date < v.end_date AND
      (s.end_date IS NULL OR s.end_date > v.start_date) AND
      s.car_id = $car_id
  ) s_standby
JOIN cars c ON c.id = $car_id
WHERE
  v.duration > ($duration * 60 * 60)
  AND v.start_range - v.end_range >= 0
  AND v.end_km - v.start_km < 1;
```
