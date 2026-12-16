ALTER TABLE public.drives
    ADD COLUMN ascent smallint,
    ADD COLUMN descent smallint;

WITH elevation_changes AS (
  SELECT
    drive_id,
    COALESCE(NULLIF(LEAST(SUM(CASE WHEN elevation_diff > 0 THEN elevation_diff ELSE 0 END), 32768), 32768), 0) as ascent,
    COALESCE(NULLIF(LEAST(SUM(CASE WHEN elevation_diff < 0 THEN ABS(elevation_diff) ELSE 0 END), 32768), 32768), 0) as descent
  FROM (
    SELECT
      drive_id,
      elevation - LAG(elevation) OVER (PARTITION BY drive_id ORDER BY date) as elevation_diff
    FROM public.positions
    WHERE elevation IS NOT NULL
  ) as changes
  GROUP BY drive_id
)
UPDATE public.drives d
SET
  ascent = ec.ascent,
  descent = ec.descent
FROM elevation_changes ec
WHERE d.id = ec.drive_id;
