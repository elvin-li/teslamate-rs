ALTER TABLE public.cars DROP CONSTRAINT cars_settings_id_fkey;
ALTER TABLE public.cars ADD CONSTRAINT cars_settings_id_fkey FOREIGN KEY (settings_id) REFERENCES public.car_settings(id) ON DELETE CASCADE;

ALTER TABLE public.charges DROP CONSTRAINT charges_charging_process_id_fkey;
ALTER TABLE public.charges ADD CONSTRAINT charges_charging_process_id_fkey FOREIGN KEY (charging_process_id) REFERENCES public.charging_processes(id) ON DELETE CASCADE;

ALTER TABLE public.charging_processes DROP CONSTRAINT charging_processes_car_id_fkey;
ALTER TABLE public.charging_processes DROP CONSTRAINT charging_processes_address_id_fkey;
ALTER TABLE public.charging_processes DROP CONSTRAINT charging_processes_geofence_id_fkey;
ALTER TABLE public.charging_processes
    ADD CONSTRAINT charging_processes_car_id_fkey FOREIGN KEY (car_id) REFERENCES public.cars(id) ON DELETE CASCADE,
    ADD CONSTRAINT charging_processes_address_id_fkey FOREIGN KEY (address_id) REFERENCES public.addresses(id) ON DELETE SET NULL,
    ADD CONSTRAINT charging_processes_geofence_id_fkey FOREIGN KEY (geofence_id) REFERENCES public.geofences(id) ON DELETE SET NULL;

ALTER TABLE public.drives DROP CONSTRAINT IF EXISTS trips_car_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT IF EXISTS drives_car_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT drives_start_position_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT drives_end_position_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT IF EXISTS trips_start_address_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT IF EXISTS trips_end_address_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT IF EXISTS drives_start_address_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT IF EXISTS drives_end_address_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT drives_start_geofence_id_fkey;
ALTER TABLE public.drives DROP CONSTRAINT drives_end_geofence_id_fkey;
ALTER TABLE public.drives
    ADD CONSTRAINT drives_car_id_fkey FOREIGN KEY (car_id) REFERENCES public.cars(id) ON DELETE CASCADE,
    ADD CONSTRAINT drives_start_position_id_fkey FOREIGN KEY (start_position_id) REFERENCES public.positions(id) ON DELETE SET NULL,
    ADD CONSTRAINT drives_end_position_id_fkey FOREIGN KEY (end_position_id) REFERENCES public.positions(id) ON DELETE SET NULL,
    ADD CONSTRAINT drives_start_address_id_fkey FOREIGN KEY (start_address_id) REFERENCES public.addresses(id) ON DELETE SET NULL,
    ADD CONSTRAINT drives_end_address_id_fkey FOREIGN KEY (end_address_id) REFERENCES public.addresses(id) ON DELETE SET NULL,
    ADD CONSTRAINT drives_start_geofence_id_fkey FOREIGN KEY (start_geofence_id) REFERENCES public.geofences(id) ON DELETE SET NULL,
    ADD CONSTRAINT drives_end_geofence_id_fkey FOREIGN KEY (end_geofence_id) REFERENCES public.geofences(id) ON DELETE SET NULL;

ALTER TABLE public.positions DROP CONSTRAINT positions_car_id_fkey;
ALTER TABLE public.positions DROP CONSTRAINT positions_drive_id_fkey;
ALTER TABLE public.positions
    ADD CONSTRAINT positions_car_id_fkey FOREIGN KEY (car_id) REFERENCES public.cars(id) ON DELETE CASCADE,
    ADD CONSTRAINT positions_drive_id_fkey FOREIGN KEY (drive_id) REFERENCES public.drives(id) ON DELETE SET NULL;

ALTER TABLE public.states DROP CONSTRAINT states_car_id_fkey;
ALTER TABLE public.states ADD CONSTRAINT states_car_id_fkey FOREIGN KEY (car_id) REFERENCES public.cars(id) ON DELETE CASCADE;

ALTER TABLE public.updates DROP CONSTRAINT updates_car_id_fkey;
ALTER TABLE public.updates ADD CONSTRAINT updates_car_id_fkey FOREIGN KEY (car_id) REFERENCES public.cars(id) ON DELETE CASCADE;
