-- Newsfeed articles are always tenant-scoped (PostgreSQL dialect).
CREATE TABLE articles (
    id BIGSERIAL PRIMARY KEY,
    tenant TEXT NOT NULL,
    author TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('draft', 'published', 'hidden')),
    created_at BIGINT NOT NULL
);

CREATE INDEX articles_tenant_id_idx ON articles (tenant, id);
