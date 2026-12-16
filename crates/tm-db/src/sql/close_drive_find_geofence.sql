-- Aligned with upstream PR #5881 (close_drive/find_geofence.sql).
SELECT g.id
FROM public.geofences g
JOIN public.positions p ON p.id = $1
WHERE
  public.earth_box(public.ll_to_earth(g.latitude::numeric, g.longitude::numeric), g.radius)
    @> public.ll_to_earth(p.latitude::numeric, p.longitude::numeric)
  AND public.earth_distance(
        public.ll_to_earth(g.latitude::numeric, g.longitude::numeric),
        public.ll_to_earth(p.latitude::numeric, p.longitude::numeric)
      ) < g.radius
ORDER BY public.earth_distance(
  public.ll_to_earth(g.latitude::numeric, g.longitude::numeric),
  public.ll_to_earth(p.latitude::numeric, p.longitude::numeric)
) ASC
LIMIT 1
