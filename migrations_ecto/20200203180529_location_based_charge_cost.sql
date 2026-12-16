ALTER TABLE public.geofences ADD COLUMN cost_per_kwh numeric(6,2);
ALTER TABLE public.car_settings ADD COLUMN free_supercharging boolean DEFAULT false NOT NULL;
