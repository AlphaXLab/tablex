CREATE TABLE "qa_rows" (
    "id" INTEGER,
    "name" TEXT,
    "note" TEXT,
    PRIMARY KEY ("id")
);
INSERT INTO "qa_rows" ("id", "name", "note") VALUES
    ('1', 'one', 'alpha'),
    ('4', NULL, NULL),
    ('5', 'one', 'alpha'),
    ('9', 'paste-name', 'paste-note');