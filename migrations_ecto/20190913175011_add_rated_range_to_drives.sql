ALTER TABLE public.positions RENAME COLUMN battery_range_km TO rated_battery_range_km;
ALTER TABLE public.drives RENAME COLUMN start_range_km TO start_ideal_range_km;
ALTER TABLE public.drives RENAME COLUMN end_range_km TO end_ideal_range_km;
ALTER TABLE public.drives
    ADD COLUMN start_rated_range_km double precision,
    ADD COLUMN end_rated_range_km double precision,
    DROP COLUMN efficiency;
ALTER TABLE public.charges ADD COLUMN rated_battery_range_km double precision;
ALTER TABLE public.charging_processes RENAME COLUMN start_range_km TO start_ideal_range_km;
ALTER TABLE public.charging_processes RENAME COLUMN end_range_km TO end_ideal_range_km;
ALTER TABLE public.charging_processes
    ADD COLUMN start_rated_range_km double precision,
    ADD COLUMN end_rated_range_km double precision,
    DROP COLUMN calculated_max_range;
