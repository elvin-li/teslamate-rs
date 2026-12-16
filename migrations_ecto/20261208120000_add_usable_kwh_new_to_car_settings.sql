ALTER TABLE public.car_settings ADD COLUMN usable_kwh_new numeric(5,2);
ALTER TABLE public.car_settings ADD CONSTRAINT positive_usable_kwh_new CHECK (usable_kwh_new > 0);
