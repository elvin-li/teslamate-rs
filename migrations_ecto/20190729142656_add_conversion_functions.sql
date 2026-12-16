CREATE FUNCTION public.convert_celsius(n double precision, unit text)
RETURNS double precision
AS $$
  SELECT
    CASE WHEN $2 = 'C' THEN $1
         WHEN $2 = 'F' THEN ($1 * 9 / 5) + 32
    END;
$$
LANGUAGE SQL
IMMUTABLE
RETURNS NULL ON NULL INPUT;

CREATE FUNCTION public.convert_km(n double precision, unit text)
RETURNS double precision
AS $$
  SELECT
    CASE WHEN $2 = 'km' THEN $1
         WHEN $2 = 'mi' THEN $1 / 1.60934
    END;
$$
LANGUAGE SQL
IMMUTABLE
RETURNS NULL ON NULL INPUT;
