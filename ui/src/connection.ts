const connectedStatuses = new Set([
  'synchronized',
  'waitingForSonosConfirmation',
  'subscriptionDegraded',
  'pollingFallback',
]);

// Fork (ADR 0901): another Windows session owns the console and the speaker.
const sessionPausedLabel = 'Paused: another user session is active';
// Fork: this tray is a client of machine-wide synchronization, which is not reachable.
const serviceUnavailableLabel = 'Synchronization service unavailable';

export type ConnectionLabel =
  'Connected' | 'Disconnected' | typeof sessionPausedLabel | typeof serviceUnavailableLabel;

export function connectionLabel(status: string): ConnectionLabel {
  if (status === 'sessionPaused') return sessionPausedLabel;
  if (status === 'serviceUnavailable') return serviceUnavailableLabel;
  return connectedStatuses.has(status) ? 'Connected' : 'Disconnected';
}
