CREATE TABLE IF NOT EXISTS modpacks (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    minecraft_version TEXT NOT NULL DEFAULT '',
    loader TEXT NOT NULL DEFAULT 'fabric',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS pack_projects (
    id UUID PRIMARY KEY,
    modpack_id UUID NOT NULL REFERENCES modpacks(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL,
    title TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'modrinth',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(modpack_id, project_id, source)
);
