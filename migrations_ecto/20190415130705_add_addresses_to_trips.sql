ALTER TABLE public.trips
    DROP COLUMN start_address,
    DROP COLUMN end_address,
    ADD COLUMN start_address_id bigint REFERENCES public.addresses(id),
    ADD COLUMN end_address_id bigint REFERENCES public.addresses(id);
