import { describe, expect, it } from "vitest";

import { decodeOwnPng, encodeFixture, encodePng, fixturesEquivalent, pngPixelsEqual } from "../scripts/vectors/encode";

const cases = (x: number) => [{ fn: "f", name: "n", input: { a: 1 }, output: [x, "NaN"] }];

describe("Referenzvektor-Vergleich", () => {
  it("identische Fixtures sind gleichwertig", () => {
    const t = encodeFixture("m", cases(0.5));
    expect(fixturesEquivalent(t, t)).toBe(true);
  });

  it("1-ulp-Abweichung aus libm (Node-Build) gilt nicht als Drift", () => {
    // Echter Fall: Math.pow/Math.log2 auf CachyOS-Node vs. Ubuntu-Node (tonemap, kontrast_minus05)
    const a = encodeFixture("m", cases(0.012296561451068527));
    const b = encodeFixture("m", cases(0.012296561451068522));
    expect(a).not.toBe(b);
    expect(fixturesEquivalent(a, b)).toBe(true);
  });

  it("echte Wertaenderung ist Drift", () => {
    const a = encodeFixture("m", cases(0.0122965614));
    const b = encodeFixture("m", cases(0.0122965615));
    expect(fixturesEquivalent(a, b)).toBe(false);
  });

  it("Struktur, Strings und Sonderwerte muessen exakt passen", () => {
    const base = encodeFixture("m", cases(0.5));
    expect(fixturesEquivalent(base, encodeFixture("m2", cases(0.5)))).toBe(false);
    expect(fixturesEquivalent(base, encodeFixture("m", cases(Number.NaN)))).toBe(false);
    expect(fixturesEquivalent(base, encodeFixture("m", [...cases(0.5), ...cases(0.5)]))).toBe(false);
    expect(fixturesEquivalent(encodeFixture("m", cases(0)), encodeFixture("m", cases(-0)))).toBe(false);
    expect(fixturesEquivalent(encodeFixture("m", cases(0)), encodeFixture("m", cases(1e-300)))).toBe(false);
  });

  it("Zahlen-Arrays stehen in einer Zeile, Ergebnis bleibt gleichwertiges JSON", () => {
    const c = [{ fn: "f", name: "n", input: { xs: [1, -0, NaN], o: {}, l: [] }, output: [[1, 2], { a: null }] }];
    const text = encodeFixture("m", c);
    expect(text).toContain('"xs": [1, "-0", "NaN"]');
    expect(text).toContain("[1, 2]");
    expect(JSON.parse(text)).toEqual(
      JSON.parse(JSON.stringify({ generator: "frontend/scripts/vectors", module: "m", cases: c }, (_k, v: unknown) =>
        typeof v === "number" && Number.isNaN(v) ? "NaN" : Object.is(v, -0) ? "-0" : v,
      )),
    );
  });

  it("PNG-Beilage: Rundreise ueber decodeOwnPng, Vergleich ueber Pixel", () => {
    const data = Uint8Array.from({ length: 3 * 2 * 4 }, (_, i) => (i * 37) & 255);
    const png = encodePng({ width: 3, height: 2, data });
    const back = decodeOwnPng(png);
    expect([back.width, back.height]).toEqual([3, 2]);
    expect(Array.from(back.data)).toEqual(Array.from(data));
    const other = Uint8Array.from(data);
    other[5] = (other[5] ?? 0) ^ 1;
    expect(pngPixelsEqual(png, encodePng({ width: 3, height: 2, data }))).toBe(true);
    expect(pngPixelsEqual(png, encodePng({ width: 3, height: 2, data: other }))).toBe(false);
    expect(pngPixelsEqual(png, encodePng({ width: 2, height: 3, data }))).toBe(false);
    expect(pngPixelsEqual(png, Uint8Array.of(1, 2, 3))).toBe(false);
  });
});
