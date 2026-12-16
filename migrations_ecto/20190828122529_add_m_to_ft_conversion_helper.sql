CREATE FUNCTION public.convert_m(n double precision, unit text)
RETURNS double precision
AS $$
  SELECT
    CASE WHEN $2 = 'm' THEN $1
         WHEN $2 = 'ft' THEN $1 * 3.28084
    END;
$$
LANGUAGE SQL
IMMUTABLE
RETURNS NULL ON NULL INPUT;
