ALTER TABLE public.drives
    ADD COLUMN start_position_id bigint REFERENCES public.positions(id),
    ADD COLUMN end_position_id bigint REFERENCES public.positions(id),
    ADD COLUMN start_geofence_id bigint REFERENCES public.geofences(id),
    ADD COLUMN end_geofence_id bigint REFERENCES public.geofences(id);
ALTER TABLE public.charging_processes
    ADD COLUMN geofence_id bigint REFERENCES public.geofences(id);
ALTER TABLE public.addresses DROP COLUMN geofence_id;
CREATE INDEX positions_ll_to_earth_latitude_longitude_index
    ON public.positions (public.ll_to_earth(latitude, longitude));
