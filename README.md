# Menreiki

[![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/ShortArrow/Menreiki)

<a href="https://get.microsoft.com/installer/download/9nll16sbkgdw?referrer=appbadge" target="_self" >
	<img src="https://get.microsoft.com/images/en-us%20dark.svg" width="200"/>
</a>

**Preserve meaning. Replace identity.** — Local-first document de-identification, pseudonymization and generalization workbench.

Menreiki detects identifying information in PDFs and images — names, organizations, product and model numbers, locations, reference numbers — entirely on your machine, and lets a human reviewer remove, mask, pseudonymize, or generalize it. Spelling variants of the same subject are unified under one consistent alias, so the derived document keeps its meaning and relationships while the original subjects become unidentifiable.

> **Status: beta, Windows only.** Detection is not exhaustive and a passing audit means the configured checks passed — it is not a guarantee of absolute safety. A human must always make the final release decision. See [docs/QUALITY.jp.md](docs/QUALITY.jp.md) for the quality model and responsibility boundaries, and [docs/PRIVACY.md](docs/PRIVACY.md) for the privacy policy (nothing is collected). Recognition needs the Windows OCR Japanese language pack; without it, pages are read with the OCR of the Windows display language and the GUI shows a warning above the candidate list and in the audit result, because Japanese identifying text is then mostly missed and the audit cannot be trusted.
>
> The audit does not check areas erased or masked with a rectangle (also when they are mixed with text rules): it re-reads the output only for the texts your decisions replace or mask. Inspect those areas in the output images by eye.

![Review workflow: detected candidates on a fictional test document](docs/images/review.png)

![After applying: names replaced in place with a consistent alias](docs/images/applied.png)

## Highlights

- **Local-first** — analysis, OCR, transformation, and auditing all run locally; the app makes no network connections. Optional LLM assistance connects to a localhost-only OpenAI-compatible endpoint.
- **Safe output** — the sanitized PDF and Markdown are rebuilt from transformed page pixels alone, so text layers, metadata, annotations, and attachments of the source can never leak into them.
- **Review workbench** — a three-pane GUI with detected candidates overlaid on page images, entity management for spelling variants, region selection per page, across all pages, or across all portrait or all landscape pages, and a re-OCR audit that reports any residual identifying text (it checks text terms only; erase/mask regions are not checked and need a visual inspection). Text that differs from a searched term only in kana size (キヤノン for キャノン) is listed for a check by eye, and the result is then "Pass with warnings" if no searched text remains.
- **Bilingual interface** — the UI is available in Japanese and English and follows the language of the OS by default, with an explicit picker in Settings. Detection itself is tuned for Japanese documents.

## Documentation

The full documentation is currently in Japanese — see **[README.jp.md](docs/README.jp.md)** for setup, CLI usage, and testing, and [docs/PRD.jp.md](docs/PRD.jp.md) for the product requirements. The command-line tool `menreiki` runs the same pipeline; `menreiki --help` lists its commands and flags. In `apps/desktop`, `npm test` runs the unit tests of the screen code; they open no browser and no app. `npm run test:screen` runs the screen tests in Chrome, which must be installed.

An English version of the documentation is planned but not yet written. Until then, the Japanese README is the authoritative reference.

## License

Licensed under either of

- MIT License ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you shall be dual licensed as above, without any additional terms or conditions.
