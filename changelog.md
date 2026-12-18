# Changelog

## Unreleased

### Changed
- **Bild-Symbol in Meine Crosshairs:** Enthält ein gespeichertes Crosshair eine Bild-Ebene (PNG/SVG), zeigt die Liste statt der winzigen Vorschau ein Bild-Symbol.

## v0.8.0

### Added
- **Taste frei wählbar und abschaltbar:** Unter Optionen → Steuerung → Ein/Aus-Taste legt ein Klick auf die Taste und ein Tastendruck die neue Taste fest (auch mit Strg/Alt/Shift). Der Schalter daneben schaltet Ein-/Ausblenden per Taste ganz ab.
- **Update-Hinweis:** reticle fragt beim Start (nach 1 Minute) und danach täglich bei GitHub, ob es eine neuere Version gibt. Wenn ja, erscheint einmal pro Version eine Tray-Meldung und im Tray-Menü der Eintrag „Update auf vX.Y.Z herunterladen“, der die Release-Seite öffnet. Nichts wird automatisch installiert. Die Prüfung läuft in einem kurzen Hilfsprozess, der Hintergrundprozess bleibt unter 2 MB. Abschaltbar unter Optionen → System → Nach Updates suchen.
- **Meine Crosshairs sperren:** Das Schloss-Symbol an einem gespeicherten Crosshair schützt es vor Überschreiben und Löschen (Umbenennen geht weiter). Ist das aktuelle Crosshair ein gesperrtes, zeigt der Reiter Form es nur an: alle Werte ausgegraut, keine Änderungen. Eine Vorlage, ein Code oder ein anderes gespeichertes Crosshair hebt das wieder auf.
- **Code kopieren je Eintrag:** Jedes gespeicherte Crosshair hat ein Kopier-Symbol, das seinen Teilen-Code in die Zwischenablage legt, ohne es vorher übernehmen zu müssen.
- **Farbe auf alle Ebenen:** Neben der Farbe einer Ebene überträgt ein Knopf die Farbe auf alle Ebenen; die Durchsichtigkeit jeder Ebene bleibt.

### Changed
- **Profile entfernt:** Es gibt nur noch ein Crosshair für alles, an oder aus. Der Reiter Profil, die Profilauswahl oben und „nur in Spielen mit Profil“ sind weg; „Beim Zielen“ und der Versatz stehen jetzt unter Optionen. Alte Config-Dateien mit Profilen laden weiter (die Profile werden ignoriert). Monitor „Automatisch“ folgt weiter jedem Fenster, das den ganzen Bildschirm füllt.
- **Neue Optik des Einstellungsfensters:** Kopfzeile mit Schalter, der das Overlay startet oder beendet, Vorschau mit kleinem Zoom-Regler, Reiter Form / Presets / Optionen als Textreiter und alle Einstellungen in abgerundeten Gruppen mit eigenen Reglern, Schaltern und Auswahlknöpfen. Meldungen erscheinen kurz unten im Fenster statt in einer festen Leiste. Hell/Dunkel steht unter Optionen → System, der Vorschau-Hintergrund unter Optionen → Anzeige.

## v0.7.0

### Added
- **Meine Crosshairs:** Im Reiter Presets stehen deine gespeicherten Crosshairs als Liste: Klick übernimmt, mit Symbolen überschreiben, umbenennen und löschen (mit Rückfrage). Das gerade aktive ist hervorgehoben. Die mitgelieferten Presets stehen darunter unter „Vorlagen“.
- **Tray-Menü „Crosshair wählen“:** Ein gespeichertes Crosshair direkt aus dem Tray für das Profil des zuletzt benutzten Spiels (oder Standard) setzen.

### Fixed
- **Valorant-Import 1:1:** Größen bleiben echte Bildschirmpixel (vorher auf die Bildhöhe umgerechnet), Linien mit Feuerfehler sitzen wie im Spiel 4 px weiter außen, Deckkraft aus eigenen Farben wird ignoriert wie im Spiel, und die Zeichenreihenfolge (innere Linien, Punkt, äußere Linien; Umrisse decken spätere Arme) entspricht dem Spiel. Gegen die Vorschau von vcrdb.net pixelgenau geprüft.

## v0.6.0

### Added
- **Vollbild-Hinweis:** Läuft ein Spiel im exklusiven Vollbild, in dem kein Overlay sichtbar ist, meldet reticle das einmal je Spiel und rät zu „Randloses Fenster“. Abschaltbar unter Optionen → Vollbild.

## v0.5.0 – erste Veröffentlichung

### Overlay
- Crosshair pixelgenau in der Bildschirmmitte, klickdurchlässig, immer im Vordergrund. Das Spiel wird nicht angefasst.
- **F8** blendet ein und aus, Tray-Symbol „r.“ (grüner Punkt = an, grau = aus).
- Monitor **Automatisch**: folgt dem Monitor des Spiels; fester Monitor wählbar.
- **Im Stream verstecken**: unsichtbar für OBS, Discord-Stream und Screenshots.
- **Mit Windows starten** (optional).
- Komplett ereignisgesteuert: im Leerlauf 0 % CPU, unter 2 MB Speicher.

### Crosshair
- Ebenen: Kreuz, Punkt, Kreis, Chevron und eigene Bilder (PNG/SVG), beliebig kombinierbar.
- Farbe mit Deckkraft, Dicke, Länge (auch getrennt waagerecht/senkrecht), Abstand, T-Form, Kontur.
- 7 mitgelieferte Presets, eigene Presets speichern.

### Profile
- Eigenes Crosshair, Versatz und Zielverhalten je Spiel; Wechsel automatisch, wenn das Spiel nach vorn kommt.
- Vorlagen für Counter-Strike 2, Valorant, PUBG, GTA V, FiveM und ROB RUN.
- **Beim Zielen** (rechte Maustaste): ausblenden solange gehalten oder ein/aus je Klick.
- Optional: nur in Spielen mit Profil anzeigen.

### Teilen
- Code kopieren und einfügen (`rtcl1:…`) – ohne Server, z. B. über Discord.
- Import von Counter-Strike-Codes (CS2 `CS…` und alte `CSGO-…`) und Valorant-Codes, umgerechnet auf deine Bildschirmhöhe.
- Export als PNG.

### Einstellungsfenster
- Schmal und minimal, Dunkel/Hell, Live-Vorschau mit Zoom. Jede Änderung ist sofort im Spiel sichtbar.
- Eigener Prozess: nach dem Schließen belegt es keinen Speicher mehr.
