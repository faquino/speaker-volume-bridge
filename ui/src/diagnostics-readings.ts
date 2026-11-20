// Fork: the speaker input format follows the audio. A Sonos Ray shows PCM 2.0
// while a computer plays, "PCM 2.0 no audio" as soon as playback stops, and
// "No input" about 10 minutes later. No speaker event reports it, so the
// Diagnostics page reads it again every few seconds while it is shown.

/** Time from the end of one periodic reading to the start of the next. */
export const DIAGNOSTICS_POLL_MS = 3_000;

/**
 * Orders Diagnostics readings. A full refresh, the periodic reading and an
 * action such as Use TV audio can overlap. The reading that started last is
 * the one shown, so an older reading that ends late cannot bring back an old
 * format. At most one periodic reading runs at a time.
 */
export class DiagnosticsReadings {
  private started = 0;
  private applied = 0;
  private polling = false;
  private nextPoll = 0;
  private readonly interval: number;

  constructor(interval = DIAGNOSTICS_POLL_MS) {
    this.interval = interval;
  }

  /** Starts a reading asked for by a refresh or an action. */
  begin(): number {
    return ++this.started;
  }

  /** Starts the periodic reading if the page is shown and one is due. */
  beginPoll(now: number, shown: boolean): number | undefined {
    if (!shown || this.polling || now < this.nextPoll) return undefined;
    this.polling = true;
    return this.begin();
  }

  /** Ends the periodic reading. The next one waits a full interval. */
  endPoll(now: number): void {
    this.polling = false;
    this.nextPoll = now + this.interval;
  }

  /**
   * Whether a finished reading is to be shown: no reading that started after
   * it was shown already. A reading that is shown becomes the newest.
   */
  accept(reading: number): boolean {
    if (reading <= this.applied) return false;
    this.applied = reading;
    return true;
  }
}

export function inputFormatText(format: string | null | undefined): string {
  return format ?? 'Unavailable';
}
