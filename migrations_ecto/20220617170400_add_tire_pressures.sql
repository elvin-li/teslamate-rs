ALTER TABLE public.positions
    ADD COLUMN tpms_pressure_fl numeric(4,1),
    ADD COLUMN tpms_pressure_fr numeric(4,1),
    ADD COLUMN tpms_pressure_rl numeric(4,1),
    ADD COLUMN tpms_pressure_rr numeric(4,1);

CREATE OR REPLACE FUNCTION public.convert_tire_pressure(n numeric(6,2), character varying)
RETURNS numeric(6,2)
LANGUAGE 'sql'
COST 100
VOLATILE
AS $BODY$
SELECT
CASE $2 WHEN 'bar' THEN $1
    WHEN 'psi' THEN $1 * 14.503773773
END;
$BODY$;
