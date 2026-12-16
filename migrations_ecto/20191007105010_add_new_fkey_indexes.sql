CREATE INDEX drives_start_position_id_index ON public.drives (start_position_id);
CREATE INDEX drives_end_position_id_index ON public.drives (end_position_id);
CREATE INDEX drives_start_geofence_id_index ON public.drives (start_geofence_id);
CREATE INDEX drives_end_geofence_id_index ON public.drives (end_geofence_id);
DROP INDEX public.positions_ll_to_earth_latitude_longitude_index;
DROP INDEX public.addresses_ll_to_earth_latitude_longitude_index;
DROP INDEX public.geofences__earth_box_ll_to_earth_latitude_longitude_radius_index;
CREATE INDEX positions_ll_to_earth_latitude_longitude_index ON public.positions USING gist (public.ll_to_earth(latitude, longitude));
CREATE INDEX addresses_ll_to_earth_latitude_longitude_index ON public.addresses USING gist (public.ll_to_earth(latitude, longitude));
