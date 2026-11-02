const connectedStatuses = new Set([
  'synchronized',
  'waitingForSonosConfirmation',
  'subscriptionDegraded',
  'pollingFallback',
]);

// Fork (ADR 0901): another Windows session owns the console and the speaker.
const sessionPausedLabel = 'Paused: another user session is active';

export type ConnectionLabel = 'Connected' | 'Disconnected' | typeof sessionPausedLabel;

export function connectionLabel(status: string): ConnectionLabel {
  if (status === 'sessionPaused') return sessionPausedLabel;
  return connectedStatuses.has(status) ? 'Connected' : 'Disconnected';
}
