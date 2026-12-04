-- NEXUS Canvas: un canvas puede pertenecer a como mucho un proyecto (NULL = sin proyecto).
ALTER TABLE canvases ADD COLUMN project_id TEXT REFERENCES projects(id) ON DELETE SET NULL;

CREATE INDEX IF NOT EXISTS idx_canvases_project ON canvases (project_id);
