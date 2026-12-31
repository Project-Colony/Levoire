//! The tables of the database, from one version to the next.

/// Each entry brings the database from one version to the next. Never change
/// one that was released: add another.
pub const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE books (
        id INTEGER PRIMARY KEY,
        -- NULL when another book is now at the place of this one.
        path BLOB UNIQUE,
        size INTEGER NOT NULL,
        modified INTEGER NOT NULL,
        fingerprint INTEGER NOT NULL,
        pages_key INTEGER,
        missing INTEGER NOT NULL DEFAULT 0,
        forgotten INTEGER NOT NULL DEFAULT 0,
        added INTEGER NOT NULL,

        -- Read from the file. NULL in `pages` means: not read yet.
        pages INTEGER,
        problem TEXT,
        title TEXT,
        number TEXT,
        volume TEXT,
        cover INTEGER NOT NULL DEFAULT 0,
        colour INTEGER,

        -- What the reader did.
        page INTEGER NOT NULL DEFAULT 0,
        offset REAL NOT NULL DEFAULT 0,
        -- The checksum of that page, to find it in another version of the file.
        page_checksum INTEGER,
        progress REAL NOT NULL DEFAULT 0,
        finished INTEGER NOT NULL DEFAULT 0,
        put_back INTEGER NOT NULL DEFAULT 0,
        opened INTEGER
    );

    CREATE TABLE bookmarks (
        id INTEGER PRIMARY KEY,
        book INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        page INTEGER NOT NULL,
        offset REAL NOT NULL,
        page_checksum INTEGER,
        note TEXT NOT NULL,
        created INTEGER NOT NULL
    );
    CREATE INDEX bookmarks_by_book ON bookmarks (book);

    CREATE TABLE series (
        folder BLOB PRIMARY KEY,
        mode TEXT,
        direction TEXT,
        fit TEXT,
        strip_zoom REAL
    );
",
    "
    -- The pages of each file, which find a place again when the file changes.
    CREATE TABLE pages (
        book INTEGER NOT NULL REFERENCES books (id) ON DELETE CASCADE,
        page INTEGER NOT NULL,
        name TEXT NOT NULL,
        -- NULL in a folder of pictures: the name and the size stand for it.
        checksum INTEGER,
        size INTEGER NOT NULL,
        -- NULL until the page was read once.
        width INTEGER,
        height INTEGER,
        PRIMARY KEY (book, page)
    ) WITHOUT ROWID;
    ALTER TABLE books ADD COLUMN page_size INTEGER;
    ALTER TABLE bookmarks ADD COLUMN page_size INTEGER;
    -- The number that the page of the place had before the file changed.
    ALTER TABLE books ADD COLUMN moved_from INTEGER;
    ALTER TABLE books ADD COLUMN finished_at INTEGER;
    CREATE INDEX books_by_contents ON books (size, fingerprint);

    -- RAR, 7-Zip and TAR archives with the name of a CBZ can be read now.
    UPDATE books SET pages = NULL, problem = NULL WHERE problem IN ('disguised', 'damaged');
",
    "
    -- The name of the page of a place, while the file does not have this page.
    ALTER TABLE books ADD COLUMN page_name TEXT;
    ALTER TABLE bookmarks ADD COLUMN page_name TEXT;
    -- The file is damaged, and only a part of its pages could be read.
    ALTER TABLE books ADD COLUMN is_partial INTEGER NOT NULL DEFAULT 0;
",
    "
    -- Two pages side by side, and the margins cut, for a series.
    ALTER TABLE series ADD COLUMN pairs INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE series ADD COLUMN margins INTEGER NOT NULL DEFAULT 0;
    -- The first page of this book goes with the second one.
    ALTER TABLE books ADD COLUMN shifted INTEGER NOT NULL DEFAULT 0;

    -- The pages that come back in the books of a series, once the reader said
    -- whether to skip them.
    CREATE TABLE repeats (
        folder BLOB NOT NULL,
        checksum INTEGER NOT NULL,
        size INTEGER NOT NULL,
        skipped INTEGER NOT NULL,
        -- A small JPEG, to recognise it.
        picture BLOB NOT NULL,
        PRIMARY KEY (folder, checksum, size)
    );
    CREATE INDEX pages_by_contents ON pages (checksum, size);

    -- The cover chosen for a series: a JPEG and the colour of the spines.
    CREATE TABLE covers (
        folder BLOB PRIMARY KEY,
        picture BLOB NOT NULL,
        colour INTEGER
    );
",
    "
    -- A novel: how many letters it has, who wrote it, and the series that its
    -- file names. `number` and `volume` are for its place there.
    ALTER TABLE books ADD COLUMN letters INTEGER;
    ALTER TABLE books ADD COLUMN author TEXT;
    ALTER TABLE books ADD COLUMN series TEXT;
    -- The letters that follow a place, to find it in another edition. `page` is
    -- the chapter then, and `offset` the share of it.
    ALTER TABLE books ADD COLUMN around TEXT;
    ALTER TABLE bookmarks ADD COLUMN around TEXT;
    -- The sentence of the bookmark, to know it without opening the book.
    ALTER TABLE bookmarks ADD COLUMN sentence TEXT NOT NULL DEFAULT '';
",
];
