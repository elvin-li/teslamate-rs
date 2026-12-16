ALTER TABLE public.charging_processes
    ADD COLUMN charge_energy_used double precision,
    ADD COLUMN charge_energy_used_confidence double precision,
    ADD COLUMN interval_sec integer;
