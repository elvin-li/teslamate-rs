ALTER TABLE public.charging_processes
    ADD COLUMN address_id bigint REFERENCES public.addresses(id);
