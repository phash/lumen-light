/**
 * Datenschutzerklaerung muss den tatsaechlichen Betrieb beschreiben
 * (Security-Audit 2026-11, B-6 und B-2): kein erfundener externer
 * Backup-Speicher, Face-Modell ohne Drittlandtransfer, Matomo-Script von
 * der eigenen Origin und nicht auf App-Seiten.
 */
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import Datenschutz from "../src/pages/Datenschutz";

function pageText(): string {
  render(<Datenschutz />, { wrapper: MemoryRouter });
  return screen.getByTestId("page-datenschutz").textContent ?? "";
}

describe("Datenschutz", () => {
  it("behauptet keinen externen Backup-Speicher", () => {
    const text = pageText();
    expect(text).not.toMatch(/externen Backup-Speicher/);
    expect(text).toMatch(/verschlüsselt/);
    expect(text).toMatch(/nur auf dem VPS/);
    expect(text).toMatch(/nach 14 Tagen/);
  });

  it("nennt keine Google-Hosts mehr fuer das Face-Modell", () => {
    const text = pageText();
    expect(text).not.toMatch(/tfhub\.dev|kaggle\.com|storage\.googleapis\.com/);
    expect(text).toMatch(/von Lumen selbst ausgeliefert/);
  });

  it("beschreibt Matomo ohne Tracking auf App-Seiten", () => {
    const text = pageText();
    expect(text).toMatch(/Bibliothek, Editor, Account und Admin/);
  });
});
