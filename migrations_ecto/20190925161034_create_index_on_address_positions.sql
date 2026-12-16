CREATE INDEX addresses_ll_to_earth_latitude_longitude_index
    ON public.addresses (public.ll_to_earth(latitude, longitude));
