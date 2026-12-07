# TextCrag Trademark Policy

"TextCrag" and the TextCrag logo and emblem (the Basalt Monolith mark and `Text|Crag` wordmark) are trademarks of Nathan Rivera.

The [MIT License](LICENSE) grants copyright permissions to use, copy, modify, and distribute the TextCrag source code and assets, **but it does not grant any trademark rights**.

## Permitted Uses Without Prior Permission

You may use the TextCrag name without prior permission to:

- Refer to the TextCrag project truthfully in articles, documentation, presentations, and tutorials.
- Redistribute **unmodified** official TextCrag releases (including source archives and binaries built directly from unmodified upstream releases).
- State truthfully that a fork or derivative work is **"based on TextCrag"** or **"a fork of TextCrag"**, provided that the fork uses its own distinct name and branding.

## Restricted Uses (Rebranding Required for Modified Distributions)

You may **not**:

- Distribute modified builds or forks under the "TextCrag" name or using the TextCrag logo or emblem.
- Use the TextCrag name, logo, or emblem in a way that implies endorsement by, affiliation with, or official status from the TextCrag project.

If you distribute a modified version or fork of TextCrag, you must change the application name, window title, icon, and brand artwork—including the branding definitions in [`crates/textcrag/src/brand/mod.rs`](crates/textcrag/src/brand/mod.rs) (`APP_NAME`, `APP_WINDOW_TITLE`, and the rendered emblem), [`crates/textcrag/src/brand/icon_gen.rs`](crates/textcrag/src/brand/icon_gen.rs), [`crates/textcrag/assets/brand/`](crates/textcrag/assets/brand/), [`crates/textcrag/assets/brand/textcrag.rc`](crates/textcrag/assets/brand/textcrag.rc), and [`scripts/build_macos_app.py`](scripts/build_macos_app.py) (`APP_NAME`, `DEFAULT_BUNDLE_ID`, and `.app`/`.dmg` packaging metadata).

## Contact

For trademark questions or permission requests, please open an issue at <https://github.com/nathanlrivera/TextCrag/issues>.
