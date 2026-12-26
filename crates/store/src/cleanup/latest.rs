/// Starts a query with the table `latest`: the newest successful result of each output of each
/// branch and pull request.
///
/// An output that failed in the newest build keeps its last good result. One that the newest build
/// does not have any more is not kept. A build whose evaluation was not completed does not count as
/// the newest, since some of its outputs may not be known.
///
/// A repo that is no longer defined keeps its results for 30 days, in case that was a mistake.
macro_rules! with_latest {
    ($query:literal) => {
        concat!(
            "WITH refs AS (
                 SELECT build_refs.repo_id, kind, build_refs.name, build_id, scope_id, finished_at,
                     evaluated_at, is_current, moved_at
                 FROM build_refs
                 JOIN builds ON builds.id = build_id
                 JOIN repos ON repos.id = build_refs.repo_id
                 WHERE (inactive_since IS NULL OR inactive_since > now() - interval '30 days')
                     AND EXISTS (SELECT 1 FROM build_refs AS now_at
                         WHERE now_at.repo_id = build_refs.repo_id AND now_at.kind = build_refs.kind
                             AND now_at.name = build_refs.name AND now_at.is_current)
             ), newest AS (
                 SELECT DISTINCT ON (repo_id, kind, name) repo_id, kind, name, build_id FROM refs
                 WHERE finished_at IS NOT NULL AND evaluated_at IS NOT NULL
                     AND EXISTS (SELECT 1 FROM outputs WHERE outputs.build_id = refs.build_id)
                 ORDER BY repo_id, kind, name, is_current DESC, moved_at DESC
             ), latest AS (
                 SELECT newest.build_id AS newest_id, good.build_id, good.scope_id,
                     good.derivation_id
                 FROM newest
                 JOIN outputs AS wanted ON wanted.build_id = newest.build_id
                 LEFT JOIN LATERAL (
                     SELECT refs.build_id, refs.scope_id, outputs.derivation_id
                     FROM refs JOIN outputs ON outputs.build_id = refs.build_id
                     WHERE refs.repo_id = newest.repo_id AND refs.kind = newest.kind
                         AND refs.name = newest.name AND outputs.attribute = wanted.attribute
                         AND outputs.state = 'succeeded'
                     ORDER BY is_current DESC, moved_at DESC LIMIT 1
                 ) AS good ON true
             ) ",
            $query
        )
    };
}

pub(super) use with_latest;
