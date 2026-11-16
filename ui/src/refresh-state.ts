// Reject reads that started before a user edit or a newer refresh.
export function canApplyRefresh(
  request: number,
  latest: number,
  revision: number,
  currentRevision: number,
  writing: boolean,
): boolean {
  return request === latest && revision === currentRevision && !writing;
}

// A full refresh reads the configuration when it starts. If a newer one
// arrived while its device reads ran (a change from another account or from
// the service), the refresh keeps the newer one. Drawing the older one would
// make the next save look made against old settings, and the service would
// refuse it as changed elsewhere. Service revisions keep rising across
// restarts, so the comparison holds then too.
export function newerConfiguration<T extends { configurationRevision?: number }>(
  read: T,
  shown: T,
): T {
  return (read.configurationRevision ?? 0) < (shown.configurationRevision ?? 0) ? shown : read;
}

// Speaker readings can overlap: one from a full refresh and one after a
// change notice. Apply each unless a reading that started later was already
// applied, or the user edited since it started. A change notice is not an
// edit: a reading it overlaps is still applied, and the notice's own reading
// follows. Rejecting it instead would leave the window empty for as long as
// notices come faster than a reading takes.
export function canApplySpeakerReading(
  reading: number,
  applied: number,
  revision: number,
  currentRevision: number,
  writing: boolean,
): boolean {
  return reading > applied && revision === currentRevision && !writing;
}
