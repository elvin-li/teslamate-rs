ALTER TABLE public.car_settings ADD COLUMN sleep_mode_enabled boolean DEFAULT true NOT NULL;
CREATE TABLE public.geofence_sleep_mode_whitelist (
    car_id bigint NOT NULL REFERENCES public.cars(id) ON DELETE CASCADE,
    geofence_id bigint NOT NULL REFERENCES public.geofences(id) ON DELETE CASCADE,
    PRIMARY KEY (car_id, geofence_id)
);
CREATE TABLE public.geofence_sleep_mode_blacklist (
    car_id bigint NOT NULL REFERENCES public.cars(id) ON DELETE CASCADE,
    geofence_id bigint NOT NULL REFERENCES public.geofences(id) ON DELETE CASCADE,
    PRIMARY KEY (car_id, geofence_id)
);
