CREATE TABLE IF NOT EXISTS reports (
  id INTEGER PRIMARY KEY,
  sent_at TEXT NOT NULL DEFAULT (datetime('now')),
  kind TEXT NOT NULL,
  system TEXT NOT NULL,
  processor TEXT NOT NULL,
  age TEXT NOT NULL,
  memory TEXT NOT NULL,
  graphics TEXT NOT NULL,
  quality TEXT NOT NULL,
  resolution TEXT NOT NULL,
  fps TEXT NOT NULL,
  jet TEXT NOT NULL,
  text TEXT NOT NULL
);
