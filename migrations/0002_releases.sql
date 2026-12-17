CREATE TABLE IF NOT EXISTS pack_releases (
    id UUID PRIMARY KEY,
    modpack_id UUID NOT NULL REFERENCES modpacks(id) ON DELETE CASCADE,
    version TEXT NOT NULL,
    minecraft_version TEXT NOT NULL,
    loader TEXT NOT NULL,
    changelog TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(modpack_id, version)
);

CREATE TABLE IF NOT EXISTS release_projects (
    id UUID PRIMARY KEY,
    release_id UUID NOT NULL REFERENCES pack_releases(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL,
    title TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'modrinth',
    UNIQUE(release_id, project_id, source)
);

-- Existing packs receive a first immutable snapshot so their current state has a version.
INSERT INTO pack_releases (id, modpack_id, version, minecraft_version, loader, changelog)
SELECT gen_random_uuid(), m.id, '1.0.0', m.minecraft_version, m.loader, 'Initial release (migrated from existing pack).'
FROM modpacks m
WHERE NOT EXISTS (SELECT 1 FROM pack_releases r WHERE r.modpack_id=m.id);

INSERT INTO release_projects (id, release_id, project_id, title, source)
SELECT gen_random_uuid(), r.id, p.project_id, p.title, p.source
FROM pack_releases r
JOIN pack_projects p ON p.modpack_id=r.modpack_id
WHERE r.version='1.0.0'
AND NOT EXISTS (SELECT 1 FROM release_projects rp WHERE rp.release_id=r.id);
