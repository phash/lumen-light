/**
 * Datenschutzerklaerung muss den tatsaechlichen Betrieb beschreiben
 * (Security-Audit 2026-11, B-6 und B-2; N9: Server nur noch Marketplace und
 * Download): kein erfundener externer Backup-Speicher, Matomo-Script von der
 * eigenen Origin und nicht auf Konto-Seiten, anonyme Download-Zaehlung mit
 * Tageshash, App-Login, oeffentliche Vorschaubilder, keine Fotos, kein
 * Feedback.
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
    expect(text).toMatch(/Keycloak-Datenbank/);
  });

  it("beschreibt Matomo ohne Tracking auf Konto- und Admin-Seiten", () => {
    const text = pageText();
    expect(text).toMatch(/Konto, Admin und Anmelde-Rückleitung/);
    expect(text).toMatch(/weder Seitenaufrufe noch Link-Klicks/);
    expect(text).toMatch(/Klicks auf externe Links und Downloads/);
  });

  it("beschreibt den Update-Hinweis der Desktop-App ohne Nutzerkennung, mit User-Agent", () => {
    const text = pageText();
    expect(text).toMatch(/5c\. Update-Hinweis der Desktop-App/);
    expect(text).toMatch(/keine Nutzer- oder Gerätekennung/);
    expect(text).toMatch(/im User-Agent stehen nur Programmname und\s+Version \(Lumen\/<Version>\)/);
    expect(text).not.toMatch(/sendet keine\s+Kennung/);
    expect(text).toMatch(/Stand: 2026-12-20/);
  });

  it("nennt, dass Fehlerprotokolle die volle Anfrage enthalten koennen", () => {
    const text = pageText();
    expect(text).toMatch(/Fehlerprotokoll die vollständige\s+Anfrage samt Suchparametern/);
  });

  it("beschreibt die anonyme Download-Zaehlung mit Tageshash", () => {
    const text = pageText();
    expect(text).toMatch(/SHA-256/);
    expect(text).toMatch(/Tages/);
    expect(text).toMatch(/\/64/);
    expect(text).toMatch(/26 Stunden/);
    expect(text).toMatch(/spätestens nach drei Tagen/);
    expect(text).toMatch(/nie in der Datenbank oder auf der\s+Platte/);
  });

  it("beschreibt den Login aus der Desktop-App", () => {
    const text = pageText();
    expect(text).toMatch(/Desktop-App/);
    expect(text).toMatch(/Schlüsselbund/);
    expect(text).toMatch(/30 Tage/);
  });

  it("nennt oeffentliche Vorschaubilder und keine Fotos auf dem Server", () => {
    const text = pageText();
    expect(text).toMatch(/bis zu ein Jahr/);
    expect(text).toMatch(/Vorschaubild/);
    expect(text).toMatch(/öffentlich/);
    expect(text).toMatch(/keine Fotos/);
  });

  it("Bio wird nicht oeffentlich gezeigt", () => {
    const text = pageText();
    expect(text).toMatch(/Bio wird nur in\s+deinem Konto gespeichert und nirgends öffentlich gezeigt/);
    expect(text).not.toMatch(/Handle und deine Bio/);
  });

  it("beschreibt, was beim Zurueckziehen bleibt und was geloescht wird", () => {
    const text = pageText();
    expect(text).toMatch(/Das Vorschaubild löscht der\s+Server dabei sofort/);
    expect(text).toMatch(/bis du dein Konto löschst/);
    expect(text).not.toMatch(/bis du sie\s+selbst löschst/);
  });

  it("enthaelt keine Abschnitte zu Feedback, Bildern im Bucket oder Gesichtserkennung", () => {
    const text = pageText();
    expect(text).not.toMatch(/Feedback/);
    expect(text).not.toMatch(/Bucket|Garage/);
    expect(text).not.toMatch(/Gesichtserkennung|Face Detection/);
    expect(text).not.toMatch(/Bibliothek|Editor/);
  });
});
