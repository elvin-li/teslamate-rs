ALTER TABLE public.charging_processes RENAME COLUMN start_soc TO start_range_km;
ALTER TABLE public.charging_processes RENAME COLUMN end_soc TO end_range_km;
