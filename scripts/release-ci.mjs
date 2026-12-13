// Preserve newest-first order, including failed and pending runs.
export function selectReleaseRun(runs, branch, sha) {
  return runs.find(run =>
    run.headBranch === branch && run.headSha === sha &&
    (run.event === 'push' || run.event === 'workflow_dispatch'))
}
