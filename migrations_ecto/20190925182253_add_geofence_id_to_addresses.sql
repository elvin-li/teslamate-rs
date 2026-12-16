ALTER TABLE public.addresses ADD COLUMN geofence_id bigint REFERENCES public.geofences(id);
ALTER TABLE public.geofences DROP COLUMN address_id;
CREATE INDEX addresses_geofence_id_index ON public.addresses (geofence_id);
