-- Newsfeed articles are always tenant-scoped.
CREATE TABLE articles (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    tenant TEXT NOT NULL,
    author TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('draft', 'published', 'hidden')),
    created_at INTEGER NOT NULL
);

CREATE INDEX articles_tenant_id_idx ON articles (tenant, id);
