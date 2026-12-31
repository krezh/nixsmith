# Backups

Only two things need a backup: PostgreSQL and the S3 bucket. The rest is in your git repo and wherever you keep your secrets, if you [installed it that way](install.md).

| What       | Holds                                    | If it is lost                                                                          |
| ---------- | ---------------------------------------- | -------------------------------------------------------------------------------------- |
| PostgreSQL | Builds, what is in which cache, pushes   | The bucket is of no use without it. The history and the pushed results are gone, and the current branches are built again |
| S3 bucket  | Results, logs and recipes                | The same                                                                               |

The bucket has only parts of results, and only the database knows which of them belong together. So it cannot be read without the database.

If you need neither the history nor the pushed results, you can leave out both backups. Then start with an empty database **and** an empty bucket.

## Making a backup

1. Back up PostgreSQL, with your operator's backups or with `pg_dump`.
2. **After that**, copy the bucket.

In this order the bucket has everything the database refers to. Clean-up waits a day before it deletes a file that is no longer needed, so the copy has to be done within a day after the database's. Files are never changed, so copying only new ones is enough.

Versioning or a replica of the bucket works as well, if deleted files stay for longer than your oldest database backup.

A bucket outside the cluster that nobody can delete by accident may be enough without a copy. Nixsmith repairs what does not fit an older database, see below.

## Restoring

Restore PostgreSQL, and the bucket if that is lost too, before the server starts. If it is running already, set `controllers.server.replicas: 0` in the values of the chart until both are there.

Whenever a server starts to run the builds, it first compares the database with the files in the bucket:

| What it finds                                                | What happens                                                                                                       |
| ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------ |
| Both fit                                                     | It goes on where the last server stopped, and asks the git hosts what it missed                                    |
| A result has lost files                                      | It leaves the cache, with everything that needs it. The newest commit of each branch and open pull request is built again if it needs the result |
| A pushed result has lost files                               | It leaves the cache too. Nixsmith may not be able to build it, so the log names it. Push it again                  |
| A log has lost its file                                      | The build stays without that log                                                                                   |
| The bucket has files that the database does not know         | They are deleted when they are a week old. Until then you can still restore a newer database                       |
| The database is empty and the bucket is not                  | The server does not start                                                                                          |
| The bucket has nothing of what the database needs            | The server changes nothing and builds nothing, and the log says why. It is probably the wrong bucket                |

To start from nothing on purpose, empty both.

Results from before the restore stay valid on your machines, since the signing keys are the same.
