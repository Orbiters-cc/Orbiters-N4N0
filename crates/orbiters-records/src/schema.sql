CREATE TABLE device_stream(generation TEXT NOT NULL, applying INTEGER NOT NULL);
INSERT INTO device_stream VALUES(lower(hex(randomblob(16))),0);
CREATE TABLE device_cursor(peer TEXT PRIMARY KEY, generation TEXT NOT NULL, pos INTEGER NOT NULL);
CREATE TABLE device_changes(seq INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, k TEXT NOT NULL, v TEXT, rev INTEGER NOT NULL, UNIQUE(kind,k));
CREATE TABLE device_visits(world TEXT, at INTEGER, name TEXT, instance TEXT, PRIMARY KEY(world,at));
CREATE TABLE device_social(person TEXT, event TEXT, activity TEXT NOT NULL, PRIMARY KEY(person,event));
CREATE TABLE device_plays(canonical TEXT PRIMARY KEY, played TEXT NOT NULL);
