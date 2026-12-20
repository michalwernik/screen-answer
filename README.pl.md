# Screen Answer

[English](README.md) · [Instrukcja](GUIDE.pl.md) · [Wydania](https://github.com/michalwernik/screen-answer/releases) · [Bezpieczeństwo](SECURITY.md)

Screen Answer to aplikacja w Rust do ćwiczenia pytań testowych. Po naciśnięciu skrótu wysyła zrzut ekranu do modelu AI obsługującego obrazy. Proponowaną odpowiedź pokazuje w zasobniku systemowym jako cyfry lub kropki. Porównaj ją z własnym kluczem odpowiedzi.

> **Przed zrobieniem zrzutu:** do wybranego dostawcy API trafia obraz **całego aktywnego monitora**, łącznie z innymi oknami i powiadomieniami. Najpierw ukryj prywatne treści. Potrzebujesz własnego klucza API, a zapytania mogą być płatne.

## Szybki start

| System | Pobierz | Wymagania |
| --- | --- | --- |
| Windows | [screen-answer.exe](https://github.com/michalwernik/screen-answer/releases/latest/download/screen-answer.exe) | Windows 10 lub 11, x64 |
| Linux | [screen-answer-linux-x86_64](https://github.com/michalwernik/screen-answer/releases/latest/download/screen-answer-linux-x86_64) | x86-64, Niri, grim z obsługą JPEG, sesyjny D-Bus i zasobnik StatusNotifierItem |

Na Windows uruchom plik bez uprawnień administratora. Program nie ma podpisu cyfrowego. Nie wyłączaj zabezpieczeń systemu. Na Linuksie wykonaj:

```sh
chmod +x screen-answer-linux-x86_64
./screen-answer-linux-x86_64
```

W kreatorze wybierz dostawcę, model i skrót klawiszowy. Wpisz klucz w ukrytym polu. Wersja 0.1.5 domyślnie korzysta z Menedżera poświadczeń Windows lub Secret Service na Linuksie. Uruchom program z `--session-only`, jeśli klucz ma pozostać wyłącznie w pamięci na czas sesji.

W [pełnej instrukcji](GUIDE.pl.md) znajdziesz opis aktualizacji, skrótów, usuwania klucza, diagnostyki i testów. [Historia zmian](CHANGELOG.md) · [Licencja MIT](LICENSE)
