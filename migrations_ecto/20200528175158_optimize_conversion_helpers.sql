DROP FUNCTION IF EXISTS public.convert_km(double precision, text);
CREATE OR REPLACE FUNCTION public.convert_km(n numeric(6,2), unit text)
RETURNS numeric(6,2)
LANGUAGE 'sql'
COST 100
VOLATILE
AS $BODY$
  SELECT
  CASE $2 WHEN 'km' THEN $1
          WHEN 'mi' THEN $1 / 1.60934
  END;
$BODY$;

DROP FUNCTION IF EXISTS public.convert_celsius(double precision, text);
CREATE OR REPLACE FUNCTION public.convert_celsius(n numeric(4,1), unit text)
RETURNS numeric(4,1)
LANGUAGE 'sql'
COST 100
VOLATILE
AS $BODY$
  SELECT
  CASE $2 WHEN 'C' THEN $1
          WHEN 'F' THEN ($1 * 9 / 5) + 32
  END;
$BODY$;
