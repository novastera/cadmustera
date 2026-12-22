# Multilingual Extraction

Multilingual support is a core requirement across all parsers and platforms.

## Priority Scripts

- Latin scripts and European languages
- Arabic and Hebrew (RTL and mixed BiDi)
- Simplified and Traditional Chinese
- Japanese (Kanji, Hiragana, Katakana, vertical text where supported)
- Korean (Hangul and mixed scripts)
- Mixed RTL/LTR tables, punctuation, and monetary values

## Design Guarantees

1. **Logical UTF-8 Order**: Extracted text is in logical Unicode order, also when a PDF stores it in visual order. `TextDirection` is `Rtl` or `Mixed`, and absent for left to right. Presentation forms (positional Arabic letters, ligatures such as `\ufb01`) are replaced by ordinary letters so that text can be searched and embedded.
2. **Font & CMap Integrity**: PDF character maps (`ToUnicode`), embedded fonts, and legacy Office codepages (`encoding_rs` via `undoc`) are checked against the reference corpus.
3. **Independent Testing**: `fixtures/accuracy.py` reports each file separately, so an English-only average never hides a script. The corpus has Arabic, Chinese, Japanese (including vertical text), and mixed-direction files.

Known limits: PDF text is taken to be stored as it looks, so the few PDFs that store right-to-left words in logical order give reversed words. Vertical Japanese and Chinese lines are read as text, but not in the right order of columns in every file. Text in PDF fonts without a known meaning is left out, with the warning `pdf_unreadable_font`.
