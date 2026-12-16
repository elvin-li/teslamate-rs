DROP INDEX public.addresses_place_id_index;
ALTER TABLE public.addresses
    DROP COLUMN place_id,
    ADD COLUMN osm_id bigint,
    ADD COLUMN osm_type text;
CREATE UNIQUE INDEX addresses_osm_id_osm_type_index ON public.addresses (osm_id, osm_type);
UPDATE public.drives SET start_address_id = NULL, end_address_id = NULL;
UPDATE public.charging_processes SET address_id = NULL;
DELETE FROM public.addresses;
ALTER SEQUENCE public.addresses_id_seq RESTART;
