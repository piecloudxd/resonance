ALTER TABLE release_projects ADD COLUMN IF NOT EXISTS slug TEXT;
ALTER TABLE release_projects ADD COLUMN IF NOT EXISTS icon_url TEXT;

UPDATE release_projects rp
SET slug = pp.slug,
    icon_url = pp.icon_url
FROM pack_releases r
JOIN pack_projects pp ON pp.modpack_id = r.modpack_id
WHERE rp.release_id = r.id
  AND rp.project_id = pp.project_id
  AND rp.source = pp.source
  AND rp.slug IS NULL
  AND rp.icon_url IS NULL;
