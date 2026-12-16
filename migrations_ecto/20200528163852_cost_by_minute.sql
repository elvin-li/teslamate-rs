CREATE TYPE public.billing_type AS ENUM ('per_kwh', 'per_minute');
ALTER TABLE public.geofences ADD COLUMN billing_type public.billing_type DEFAULT 'per_kwh' NOT NULL;
ALTER TABLE public.geofences RENAME COLUMN cost_per_kwh TO cost_per_unit;
