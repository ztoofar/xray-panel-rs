import { describe, it, expect } from 'vitest';

import { computeTrafficDisplay } from '@/lib/clients/traffic-display';

describe('computeTrafficDisplay', () => {
  const gb = 1024 * 1024 * 1024;

  it('uses the larger direction (max of up/down) for quota and remaining', () => {
    const d = computeTrafficDisplay(
      { up: 0.4 * gb, down: 0.5 * gb, total: gb, enabled: true, trafficDiff: 0 },
      false,
    );
    expect(d.used).toBe(0.5 * gb);
    expect(d.percent).toBe(50);
    expect(d.isUnlimited).toBe(false);
    expect(d.isDepleted).toBe(false);
    expect(d.remaining).toBe(0.5 * gb);
  });

  it('displays current-month max(up, down) while computing quota against cumulative max(up, down)', () => {
    const d = computeTrafficDisplay(
      {
        up: 0.4 * gb,
        down: 0.8 * gb,
        monthlyUp: 0.1 * gb,
        monthlyDown: 0.25 * gb,
        total: gb,
        enabled: true,
        trafficDiff: 0,
      },
      false,
    );
    expect(d.used).toBe(0.25 * gb);
    expect(d.percent).toBe(80);
    expect(d.remaining).toBeCloseTo(0.2 * gb);
  });

  it('does not mark client depleted when sum >= total but both directions are below total', () => {
    const d = computeTrafficDisplay(
      { up: 0.6 * gb, down: 0.6 * gb, total: gb, enabled: true, trafficDiff: 0 },
      false,
    );
    expect(d.isDepleted).toBe(false);
    expect(d.status).toBeUndefined();
    expect(d.percent).toBe(60);
    expect(d.remaining).toBeCloseTo(0.4 * gb);
  });

  it('returns 100% bar for unlimited clients', () => {
    const d = computeTrafficDisplay(
      { up: 5 * gb, down: 2 * gb, total: 0, enabled: true, trafficDiff: 0 },
      false,
    );
    expect(d.used).toBe(5 * gb);
    expect(d.percent).toBe(100);
    expect(d.isUnlimited).toBe(true);
    expect(d.strokeColor).toBe('#722ed1');
  });

  it('marks depleted clients with exception status when either direction reaches total', () => {
    const d = computeTrafficDisplay(
      { up: gb, down: 0, total: gb, enabled: true, trafficDiff: 0 },
      false,
    );
    expect(d.isDepleted).toBe(true);
    expect(d.status).toBe('exception');
    expect(d.percent).toBe(100);
  });

  it('uses gray stroke when client is disabled', () => {
    const d = computeTrafficDisplay(
      { up: 0.5 * gb, down: 0, total: gb, enabled: false, trafficDiff: 0 },
      false,
    );
    expect(d.strokeColor).toBe('#bcbcbc');
    expect(d.status).toBeUndefined();
  });

  it('uses warning color near traffic limit', () => {
    const diff = 0.1 * gb;
    const d = computeTrafficDisplay(
      { up: 0.95 * gb, down: 0, total: gb, enabled: true, trafficDiff: diff },
      false,
    );
    expect(d.strokeColor).toBe('#faad14');
  });
});
