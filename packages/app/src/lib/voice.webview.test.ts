// The Android WebView crashes its renderer on the on-device speech probe, so the probe must not run there.
import { describe, expect, it, vi } from 'vitest';
import { checkOnDeviceVoice, type SpeechRecognitionCtor } from './voice';

const WEBVIEW = 'Mozilla/5.0 (Linux; Android 14; Pixel 8 Build/AP1A; wv) AppleWebKit/537.36 Chrome/126.0 Mobile Safari/537.36';
const CHROME = 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/126.0 Mobile Safari/537.36';

function ctor() {
  const made = vi.fn();
  const available = vi.fn(async () => 'available');
  class Fake {
    processLocally = true;
    static available = available;
    constructor() {
      made();
    }
  }
  return { Fake: Fake as unknown as SpeechRecognitionCtor, made, available };
}

describe('checkOnDeviceVoice in the Android WebView', () => {
  it('never builds or asks the recognizer there', async () => {
    const { Fake, made, available } = ctor();
    expect(await checkOnDeviceVoice(Fake, 'en-US', WEBVIEW)).toEqual({ ok: false, reason: 'no-on-device' });
    expect(made).not.toHaveBeenCalled();
    expect(available).not.toHaveBeenCalled();
  });

  it('still checks in a normal browser', async () => {
    const { Fake, available } = ctor();
    expect(await checkOnDeviceVoice(Fake, 'en-US', CHROME)).toEqual({ ok: true });
    expect(available).toHaveBeenCalled();
  });
});
