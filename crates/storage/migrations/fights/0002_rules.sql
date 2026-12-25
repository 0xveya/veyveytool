-- What a category forbids, named as in `rules::Rule`.
CREATE TABLE category_rule (
    category INTEGER NOT NULL REFERENCES category (id) ON DELETE CASCADE,
    rule TEXT NOT NULL,
    PRIMARY KEY (category, rule)
) STRICT, WITHOUT ROWID;
