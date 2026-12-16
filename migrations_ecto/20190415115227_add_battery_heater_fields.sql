ALTER TABLE public.positions
    ADD COLUMN battery_heater boolean,
    ADD COLUMN battery_heater_on boolean,
    ADD COLUMN battery_heater_no_power boolean;
ALTER TABLE public.charges
    ADD COLUMN battery_heater boolean,
    ADD COLUMN battery_heater_no_power boolean;
