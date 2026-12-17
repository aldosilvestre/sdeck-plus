# Stream Deck editor prototypes

Location `odd/tasks/editor-prototypes.md` on `design/editor-prototypes` from `2df881e`.

Compare three ways to give the deck, selection and editing controls a clear hierarchy before changing GTK. Keep prior artboards and production untouched. Use English, local sample data and an offline HTML file. Never run a real action.

- [x] T1 Built and checked `design/main-window/prototype.html` in `8b35670`. Delegated for original layout and interaction design plus browser testing. Compare Minimal (inline editing), Studio (library and inspector), Linux (GTK sidebar and rows) with shared state, editable bindings, simulated feedback and the keyboard picker.

Verify via headless Chromium on file URLs at 1120×884 and 1366×768. Exercise the picker, inputs, profile changes, saving and testing. Check screenshots, overflow and console errors. New visual exploration has no existing runnable RED test. Use browser scenarios and structural checks. Rollback removes the standalone file.

Delivery strategy was ask-on-risk. The user chose feature-branch-chain. Forecast about 400 lines. Slice 1 holds 8b35670 (603 additions including inline SVGs and the picker kept together for offline use). No PR opened.

The writer and independent verifier both passed the local Playwright checks with headless Chromium at 1120×884, 1366×768 and 390×844. The sandbox blocked Chromium initially. The approved off-screen run succeeded. All variants passed layout, keyboard, profile, binding, test feedback, reduced motion and console checks. Reload keeps the layout and resets edits. The staged whitespace check passed. Native risk assessment and review unavailable (gentle-ai missing). Treated as high for verification.

Next step is user selection before any GTK implementation.
