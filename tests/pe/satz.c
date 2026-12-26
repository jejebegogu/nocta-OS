/* Textsatz mit DirectWrite: Umbruch, Ausrichtung, Kürzung, Schreibrichtung, Treffer, eigener Zeichner,
 * eingebettete Objekte, Textanalyse; dazu DrawText und DrawTextLayout von Direct2D. Die Schriften sind
 * auf jedem Rechner andere, deshalb vergleicht das Programm Maße nur miteinander. */
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <d2d1.h>
#include <dwrite_1.h>
#include <wincodec.h>
#include <math.h>
#include <stdio.h>

#define RANGE(a, n) ((DWRITE_TEXT_RANGE){(a), (n)})
#define FREE(o) IUnknown_Release((IUnknown *)(o))
#define NEAR_TO(a, b) (fabs((a) - (b)) < 0.05)
static IDWriteFactory *f;
static IDWriteTextFormat *fmt;

/* ---- Eigener Zeichner: schreibt mit, was der Satz malen lässt ---- */
static struct {
    int runs, unders, strikes, objects;
    float x, y, end, first, under_w, run_w;
    UINT32 glyphs, level, chars, pos;
    void *effect;
    WCHAR locale[16];
} log_;
static HRESULT WINAPI r_qi(IDWriteTextRenderer *t, REFIID i, void **o) { (void)i; *o = t; return S_OK; }
static ULONG WINAPI r_ref(IDWriteTextRenderer *t) { (void)t; return 1; }
static HRESULT WINAPI r_snap(IDWriteTextRenderer *t, void *c, BOOL *o) { (void)t; (void)c; *o = FALSE; return S_OK; }
static HRESULT WINAPI r_matrix(IDWriteTextRenderer *t, void *c, DWRITE_MATRIX *m) {
    static const DWRITE_MATRIX one = {1, 0, 0, 1, 0, 0};
    (void)t; (void)c; *m = one; return S_OK;
}
static HRESULT WINAPI r_dip(IDWriteTextRenderer *t, void *c, FLOAT *o) { (void)t; (void)c; *o = 1; return S_OK; }
static HRESULT WINAPI r_run(IDWriteTextRenderer *t, void *c, FLOAT x, FLOAT y, DWRITE_MEASURING_MODE m, const DWRITE_GLYPH_RUN *r,
                            const DWRITE_GLYPH_RUN_DESCRIPTION *d, IUnknown *e) {
    float w = 0;
    (void)t; (void)m;
    for (UINT32 i = 0; i < r->glyphCount; i++) w += r->glyphAdvances[i];
    if (!log_.runs++) log_.first = x;
    log_.x = x, log_.y = y, log_.run_w = w, log_.glyphs += r->glyphCount, log_.level = r->bidiLevel;
    if (x + w > log_.end) log_.end = x + w;
    log_.chars += d->stringLength, log_.pos = d->textPosition;
    if (e) log_.effect = e;
    lstrcpynW(log_.locale, d->localeName, 16);
    return c == (void *)0x1234 ? S_OK : E_FAIL;
}
static HRESULT WINAPI r_under(IDWriteTextRenderer *t, void *c, FLOAT x, FLOAT y, const DWRITE_UNDERLINE *u, IUnknown *e) {
    (void)t; (void)c; (void)x; (void)y; (void)e;
    log_.unders += u->thickness > 0 && u->offset > 0 && u->runHeight > 0 && u->localeName[0];
    log_.under_w = u->width;
    return S_OK;
}
static HRESULT WINAPI r_strike(IDWriteTextRenderer *t, void *c, FLOAT x, FLOAT y, const DWRITE_STRIKETHROUGH *u, IUnknown *e) {
    (void)t; (void)c; (void)x; (void)y; (void)e;
    log_.strikes += u->thickness > 0 && u->offset < 0 && u->localeName[0];
    return S_OK;
}
static HRESULT WINAPI r_object(IDWriteTextRenderer *t, void *c, FLOAT x, FLOAT y, IDWriteInlineObject *o, BOOL s, BOOL r, IUnknown *e) {
    log_.objects++;
    return IDWriteInlineObject_Draw(o, c, t, x, y, s, r, e);
}
static IDWriteTextRendererVtbl r_table = {r_qi, r_ref, r_ref, r_snap, r_matrix, r_dip, r_run, r_under, r_strike, r_object};
static IDWriteTextRenderer renderer = {&r_table};

/* ---- Eigenes eingebettetes Objekt: 30 breit, 40 hoch, Grundlinie bei 35 ---- */
static float object_x, object_y;
static HRESULT WINAPI o_qi(IDWriteInlineObject *t, REFIID i, void **o) { (void)i; *o = t; return S_OK; }
static ULONG WINAPI o_ref(IDWriteInlineObject *t) { (void)t; return 1; }
static HRESULT WINAPI o_draw(IDWriteInlineObject *t, void *c, IDWriteTextRenderer *r, FLOAT x, FLOAT y, BOOL s, BOOL l, IUnknown *e) {
    (void)t; (void)c; (void)r; (void)s; (void)l; (void)e;
    object_x = x, object_y = y;
    return S_OK;
}
static HRESULT WINAPI o_metrics(IDWriteInlineObject *t, DWRITE_INLINE_OBJECT_METRICS *m) {
    (void)t; m->width = 30, m->height = 40, m->baseline = 35, m->supportsSideways = FALSE; return S_OK;
}
static HRESULT WINAPI o_over(IDWriteInlineObject *t, DWRITE_OVERHANG_METRICS *m) { (void)t; memset(m, 0, sizeof *m); return S_OK; }
static HRESULT WINAPI o_breaks(IDWriteInlineObject *t, DWRITE_BREAK_CONDITION *a, DWRITE_BREAK_CONDITION *b) {
    (void)t; *a = *b = DWRITE_BREAK_CONDITION_NEUTRAL; return S_OK;
}
static IDWriteInlineObjectVtbl o_table = {o_qi, o_ref, o_ref, o_draw, o_metrics, o_over, o_breaks};
static IDWriteInlineObject object = {&o_table};

/* ---- Quelle und Senke der Textanalyse ---- */
static const WCHAR sample[] = L"ab \x05D0\x05D1 fi";
static char seen[256];
static HRESULT WINAPI s_qi(IDWriteTextAnalysisSource *t, REFIID i, void **o) { (void)i; *o = t; return S_OK; }
static ULONG WINAPI s_ref(IDWriteTextAnalysisSource *t) { (void)t; return 1; }
/* Der Text kommt in zwei Stücken */
static HRESULT WINAPI s_at(IDWriteTextAnalysisSource *t, UINT32 p, const WCHAR **s, UINT32 *n) {
    UINT32 end = p < 4 ? 4 : lstrlenW(sample);
    (void)t; *s = p < end ? sample + p : NULL; *n = p < end ? end - p : 0; return S_OK;
}
static HRESULT WINAPI s_before(IDWriteTextAnalysisSource *t, UINT32 p, const WCHAR **s, UINT32 *n) {
    (void)t; *s = p ? sample : NULL; *n = p; return S_OK;
}
static DWRITE_READING_DIRECTION WINAPI s_dir(IDWriteTextAnalysisSource *t) { (void)t; return DWRITE_READING_DIRECTION_LEFT_TO_RIGHT; }
static HRESULT WINAPI s_locale(IDWriteTextAnalysisSource *t, UINT32 p, UINT32 *n, const WCHAR **s) {
    (void)t; *n = lstrlenW(sample) - p; *s = L"de-de"; return S_OK;
}
static HRESULT WINAPI s_numbers(IDWriteTextAnalysisSource *t, UINT32 p, UINT32 *n, IDWriteNumberSubstitution **s) {
    (void)t; *n = lstrlenW(sample) - p; *s = NULL; return S_OK;
}
static IDWriteTextAnalysisSourceVtbl s_table = {s_qi, s_ref, s_ref, s_at, s_before, s_dir, s_locale, s_numbers};
static IDWriteTextAnalysisSource source = {&s_table};
static DWRITE_SCRIPT_ANALYSIS latin, other;
#define NOTE(...) sprintf(seen + strlen(seen), __VA_ARGS__)
static HRESULT WINAPI k_qi(IDWriteTextAnalysisSink *t, REFIID i, void **o) { (void)i; *o = t; return S_OK; }
static ULONG WINAPI k_ref(IDWriteTextAnalysisSink *t) { (void)t; return 1; }
static HRESULT WINAPI k_script(IDWriteTextAnalysisSink *t, UINT32 p, UINT32 n, const DWRITE_SCRIPT_ANALYSIS *a) {
    (void)t; if (p == 0) latin = *a; else if (a->script != latin.script) other = *a;
    NOTE(" %u+%u", p, n); return S_OK;
}
static HRESULT WINAPI k_breaks(IDWriteTextAnalysisSink *t, UINT32 p, UINT32 n, const DWRITE_LINE_BREAKPOINT *b) {
    (void)t; NOTE(" %u:", p);
    for (UINT32 i = 0; i < n; i++) NOTE("%d%d%s", b[i].breakConditionBefore, b[i].breakConditionAfter, b[i].isWhitespace ? "_" : ",");
    return S_OK;
}
static HRESULT WINAPI k_bidi(IDWriteTextAnalysisSink *t, UINT32 p, UINT32 n, UINT8 e, UINT8 r) {
    (void)t; NOTE(" %u+%u=%d/%d", p, n, e, r); return S_OK;
}
static HRESULT WINAPI k_numbers(IDWriteTextAnalysisSink *t, UINT32 p, UINT32 n, IDWriteNumberSubstitution *s) {
    (void)t; (void)p; (void)n; (void)s; return S_OK;
}
static IDWriteTextAnalysisSinkVtbl k_table = {k_qi, k_ref, k_ref, k_script, k_breaks, k_bidi, k_numbers};
static IDWriteTextAnalysisSink sink = {&k_table};

static IDWriteTextLayout *make(const WCHAR *s, float w, float h) {
    IDWriteTextLayout *l = NULL;
    HRESULT hr = IDWriteFactory_CreateTextLayout(f, s, lstrlenW(s), fmt, w, h, &l);
    if (hr) printf("CreateTextLayout 0x%lx\n", hr);
    return l;
}
static float width_of(const WCHAR *s) {
    IDWriteTextLayout *l = make(s, 10000, 100);
    DWRITE_TEXT_METRICS m;
    IDWriteTextLayout_GetMetrics(l, &m);
    IDWriteTextLayout_Release(l);
    return m.widthIncludingTrailingWhitespace;
}
static HRESULT draw(IDWriteTextLayout *l, float x, float y) {
    memset(&log_, 0, sizeof log_);
    log_.end = -1e9f;
    return IDWriteTextLayout_Draw(l, (void *)0x1234, &renderer, x, y);
}

static void formats(void) {
    WCHAR name[32], loc[16];
    FLOAT height, base;
    DWRITE_LINE_SPACING_METHOD method;
    HRESULT small = IDWriteTextFormat_GetFontFamilyName(fmt, name, 4);
    IDWriteTextFormat_GetFontFamilyName(fmt, name, 32);
    IDWriteTextFormat_GetLocaleName(fmt, loc, 16);
    IDWriteTextFormat_GetLineSpacing(fmt, &method, &height, &base);
    printf("format %ls %u %ls %d %d %d %.0f tab %.0f, zu eng 0x%lx, falsch 0x%lx 0x%lx, abstand %d\n", name,
           IDWriteTextFormat_GetFontFamilyNameLength(fmt), loc, IDWriteTextFormat_GetFontWeight(fmt), IDWriteTextFormat_GetFontStyle(fmt),
           IDWriteTextFormat_GetFontStretch(fmt), IDWriteTextFormat_GetFontSize(fmt), IDWriteTextFormat_GetIncrementalTabStop(fmt), small,
           IDWriteTextFormat_SetTextAlignment(fmt, 9), IDWriteTextFormat_SetIncrementalTabStop(fmt, -1), method);
}

static void wrapping(void) {
    DWRITE_LINE_METRICS lm[8];
    DWRITE_TEXT_METRICS m;
    DWRITE_CLUSTER_METRICS cm[32];
    UINT32 n = 0, c = 0;
    float two = width_of(L"aaa bbb"), min = 0;
    IDWriteTextLayout *l = make(L"aaa bbb ccc", two + 1, 100);
    HRESULT few = IDWriteTextLayout_GetLineMetrics(l, lm, 1, &n);
    IDWriteTextLayout_GetLineMetrics(l, lm, 8, &n);
    IDWriteTextLayout_GetMetrics(l, &m);
    IDWriteTextLayout_GetClusterMetrics(l, cm, 32, &c);
    IDWriteTextLayout_DetermineMinWidth(l, &min);
    printf("umbruch 0x%lx zeilen %u: %u/%u %u/%u, breite %d mit rand %d hoehe %d, einheiten %u leer %d umbruch %d %d, mindestens %d\n", few, n,
           lm[0].length, lm[0].trailingWhitespaceLength, lm[1].length, lm[1].trailingWhitespaceLength, NEAR_TO(m.width, two),
           m.widthIncludingTrailingWhitespace > m.width, NEAR_TO(m.height, lm[0].height + lm[1].height), c, cm[3].isWhitespace,
           cm[3].canWrapLineAfter, cm[1].canWrapLineAfter,
           NEAR_TO(min, max(width_of(L"bbb"), max(width_of(L"aaa"), width_of(L"ccc")))));
    IDWriteTextLayout_SetWordWrapping(l, DWRITE_WORD_WRAPPING_NO_WRAP);
    IDWriteTextLayout_GetLineMetrics(l, lm, 8, &n);
    printf("ohne umbruch %u", n);
    IDWriteTextLayout_SetWordWrapping(l, DWRITE_WORD_WRAPPING_WRAP);
    IDWriteTextLayout_Release(l);
    l = make(L"aaa aaa aaa", width_of(L"aa") + 1, 100);
    IDWriteTextLayout_GetLineMetrics(l, lm, 8, &n);
    printf(", im wort %u: %u %u", n, lm[0].length, lm[1].length);
    IDWriteTextLayout_SetMaxWidth(l, 0);
    IDWriteTextLayout_GetLineMetrics(l, lm, 8, &n);
    printf(", breite 0: %u\n", n);
    IDWriteTextLayout_Release(l);
    l = make(L"a\r\nb\n", 1000, 100);
    IDWriteTextLayout_GetLineMetrics(l, lm, 8, &n);
    printf("absaetze %u: %u/%u %u/%u %u/%u hoch %d\n", n, lm[0].length, lm[0].newlineLength, lm[1].length, lm[1].newlineLength,
           lm[2].length, lm[2].newlineLength, NEAR_TO(lm[2].height, lm[0].height));
    IDWriteTextLayout_SetLineSpacing(l, DWRITE_LINE_SPACING_METHOD_UNIFORM, 50, 40);
    IDWriteTextLayout_SetParagraphAlignment(l, DWRITE_PARAGRAPH_ALIGNMENT_FAR);
    IDWriteTextLayout_GetMetrics(l, &m);
    draw(l, 0, 0.3f);
    printf("fester abstand %.0f ab %.0f, grundlinie %.2f", m.height, m.top, log_.y);
    IDWriteTextLayout_Release(l);
    l = make(L"", 1000, 100);
    IDWriteTextLayout_GetLineMetrics(l, lm, 8, &n);
    printf(", leer %u/%u hoch %d\n", n, lm[0].length, lm[0].height > 15);
    IDWriteTextLayout_Release(l);
    l = make(L"a\tb", 1000, 100);
    IDWriteTextLayout_GetClusterMetrics(l, cm, 32, &c);
    printf("tabulator %d\n", NEAR_TO(cm[0].width + cm[1].width, 80));
    IDWriteTextLayout_Release(l);
}

static void aligning(void) {
    float w = width_of(L"wort");
    IDWriteTextLayout *l = make(L"wort", 200, 100);
    int ok[3];
    for (int i = 0; i < 3; i++) {
        static const DWRITE_TEXT_ALIGNMENT how[] = {DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_ALIGNMENT_CENTER};
        float want[] = {0, 200 - w, (200 - w) / 2};
        IDWriteTextLayout_SetTextAlignment(l, how[i]);
        draw(l, 10, 0);
        ok[i] = NEAR_TO(log_.x, 10 + want[i]) && log_.y == floorf(log_.y);
    }
    /* Office misst mittigen Text mit fast unbegrenztem Platz. */
    DWRITE_TEXT_METRICS m;
    IDWriteTextLayout_SetMaxWidth(l, 1 << 30);
    IDWriteTextLayout_GetMetrics(l, &m);
    printf("mittig ohne grenze %d\n", NEAR_TO(m.width, w));
    IDWriteTextLayout_Release(l);
    l = make(L"eins zwei drei vier", width_of(L"eins zwei drei") + 9, 100);
    IDWriteTextLayout_SetTextAlignment(l, DWRITE_TEXT_ALIGNMENT_JUSTIFIED);
    IDWriteTextLayout_GetMetrics(l, &m);
    printf("ausrichtung %d %d %d, blocksatz %d\n", ok[0], ok[1], ok[2], NEAR_TO(m.width, m.layoutWidth) && m.lineCount == 2);
    IDWriteTextLayout_Release(l);
}

static void trimming(void) {
    IDWriteInlineObject *sign = NULL;
    DWRITE_TRIMMING t = {DWRITE_TRIMMING_GRANULARITY_CHARACTER, 0, 0};
    DWRITE_INLINE_OBJECT_METRICS sm;
    DWRITE_LINE_METRICS lm;
    DWRITE_HIT_TEST_METRICS hit;
    UINT32 n;
    float x, y;
    HRESULT a = IDWriteFactory_CreateEllipsisTrimmingSign(f, fmt, &sign);
    IDWriteInlineObject_GetMetrics(sign, &sm);
    IDWriteTextLayout *l = make(L"C:\\ein\\langer\\Pfad\\datei.txt", 150, 100);
    IDWriteTextLayout_SetWordWrapping(l, DWRITE_WORD_WRAPPING_NO_WRAP);
    IDWriteTextLayout_SetTrimming(l, &t, sign);
    IDWriteTextLayout_GetLineMetrics(l, &lm, 1, &n);
    IDWriteTextLayout_HitTestTextPosition(l, 27, FALSE, &x, &y, &hit);
    HRESULT d = draw(l, 0, 0);
    printf("kuerzen 0x%lx zeichen %d, gekuerzt %d 0x%lx laeufe %d objekte %d passt %d versteckt %d", a, NEAR_TO(sm.width, width_of(L"\x2026")),
           lm.isTrimmed, d, log_.runs, log_.objects, log_.end <= 150.01, hit.isTrimmed);
    t.delimiter = '\\', t.delimiterCount = 1;
    IDWriteTextLayout_SetTrimming(l, &t, sign);
    draw(l, 0, 0);
    printf(", schluss ab %u passt %d\n", log_.pos, log_.end <= 150.01);
    IDWriteTextLayout_Release(l);
    IDWriteInlineObject_Release(sign);
}

static void ranges(void) {
    DWRITE_TEXT_RANGE r = {5, 3}, got;
    BOOL on;
    FLOAT size;
    IDWriteTextLayout *l = make(L"eins und zwei", 1000, 100);
    IDWriteTextLayout_SetUnderline(l, TRUE, r);
    IDWriteTextLayout_SetStrikethrough(l, TRUE, r);
    IDWriteTextLayout_SetFontSize(l, 40, r);
    IDWriteTextLayout_SetDrawingEffect(l, (IUnknown *)&object, r);
    IDWriteTextLayout_SetLocaleName(l, L"en-us", RANGE(9, 4));
    IDWriteTextLayout_GetUnderline(l, 6, &on, &got);
    IDWriteTextLayout_GetFontSize(l, 9, &size, NULL);
    DWRITE_TEXT_RANGE rest;
    IDWriteTextLayout_GetFontWeight(l, 0, (DWRITE_FONT_WEIGHT *)&size, &rest);
    draw(l, 0, 0);
    printf("bereiche %d %u+%u, alles %u+%x, laeufe %d striche %d %d breit %d wirkung %d sprache %ls\n", on, got.startPosition, got.length,
           rest.startPosition, rest.length, log_.runs, log_.unders, log_.strikes, NEAR_TO(log_.under_w, 2 * width_of(L"und")),
           log_.effect == &object, log_.locale);
    IDWriteTextLayout_SetInlineObject(l, &object, RANGE(0, 5));
    DWRITE_LINE_METRICS lm;
    UINT32 n;
    IDWriteTextLayout_GetLineMetrics(l, &lm, 1, &n);
    draw(l, 5, 0);
    printf("objekt %d bei %.0f oben %d, text danach %d, hoch %d\n", log_.objects, object_x, object_y >= 0 && object_y < 20,
           NEAR_TO(log_.first, 35), lm.height >= 40);
    IDWriteTypography *ty = NULL;
    DWRITE_FONT_FEATURE liga = {DWRITE_FONT_FEATURE_TAG_STANDARD_LIGATURES, 0}, back = {0};
    IDWriteFactory_CreateTypography(f, &ty);
    IDWriteTypography_AddFontFeature(ty, liga);
    IDWriteTypography_GetFontFeature(ty, 0, &back);
    IDWriteTextLayout *t = make(L"ffi", 1000, 100);
    IDWriteTextLayout_SetTypography(t, ty, RANGE(0, 3));
    draw(t, 0, 0);
    printf("merkmale %u %d, ohne ligatur %u\n", IDWriteTypography_GetFontFeatureCount(ty), back.nameTag == liga.nameTag, log_.glyphs);
    IDWriteTextLayout_Release(t);
    printf("frei %lu", IDWriteTypography_Release(ty));
    printf(" %lu\n", IDWriteTextLayout_Release(l));
}

static void hits(void) {
    static const WCHAR text[] = L"ab \x05D0\x05D1\x05D2 cd";
    IDWriteTextLayout *l = make(text, 1000, 100);
    DWRITE_HIT_TEST_METRICS m, r[8];
    BOOL trailing, inside;
    float x[10], y;
    int same = 0;
    UINT32 n;
    for (int i = 0; i < 9; i++) {
        DWRITE_HIT_TEST_METRICS p;
        IDWriteTextLayout_HitTestTextPosition(l, i, FALSE, &x[i], &y, &p);
        IDWriteTextLayout_HitTestPoint(l, p.left + p.width / 4, 5, &trailing, &inside, &m);
        same += m.textPosition == (UINT32)i && inside && trailing == (p.bidiLevel & 1);
    }
    IDWriteTextLayout_HitTestTextPosition(l, 9, FALSE, &x[9], &y, &m);
    IDWriteTextLayout_HitTestPoint(l, 900, 5, &trailing, &inside, r);
    HRESULT few = IDWriteTextLayout_HitTestTextRange(l, 1, 6, 0, 0, r, 1, &n);
    IDWriteTextLayout_HitTestTextRange(l, 1, 6, 7, 0, r, 8, &n);
    printf("treffer %d, rechtslaeufig %d, ende %d, daneben %d %d, bereich 0x%lx %u: %u+%u %u+%u %u+%u stufe %u versatz %d\n", same,
           x[3] > x[4] && x[4] > x[5] && NEAR_TO(x[3], x[6]), NEAR_TO(x[9], width_of(text)), trailing, inside, few, n, r[0].textPosition,
           r[0].length, r[1].textPosition, r[1].length, r[2].textPosition, r[2].length, r[1].bidiLevel, NEAR_TO(r[0].left, x[1] + 7));
    draw(l, 0, 0);
    printf("laeufe %d zeichen %u", log_.runs, log_.chars);
    IDWriteTextLayout_SetReadingDirection(l, DWRITE_READING_DIRECTION_RIGHT_TO_LEFT);
    draw(l, 0, 0);
    DWRITE_TEXT_METRICS tm;
    IDWriteTextLayout_GetMetrics(l, &tm);
    printf(", von rechts %d %d, senkrecht 0x%lx\n", NEAR_TO(tm.left + tm.width, 1000), log_.end > 990,
           IDWriteTextLayout_SetReadingDirection(l, DWRITE_READING_DIRECTION_TOP_TO_BOTTOM));
    IDWriteTextLayout_Release(l);
}

static void analysis(void) {
    IDWriteTextAnalyzer *a = NULL;
    IDWriteTextAnalyzer1 *a1 = NULL;
    IDWriteFontCollection *fonts;
    IDWriteFontFamily *family;
    IDWriteFont *font;
    IDWriteFontFace *face;
    UINT32 i, n = 0;
    BOOL found, simple = 9;
    IDWriteFactory_CreateTextAnalyzer(f, &a);
    UINT32 len = lstrlenW(sample);
    NOTE("schrift");
    IDWriteTextAnalyzer_AnalyzeScript(a, &source, 0, len, &sink);
    NOTE(", richtung");
    IDWriteTextAnalyzer_AnalyzeBidi(a, &source, 0, len, &sink);
    NOTE(", umbruch");
    IDWriteTextAnalyzer_AnalyzeLineBreakpoints(a, &source, 0, len, &sink);
    printf("%s\n", seen);
    IDWriteFactory_GetSystemFontCollection(f, &fonts, FALSE);
    IDWriteFontCollection_FindFamilyName(fonts, L"Segoe UI", &i, &found);
    IDWriteFontCollection_GetFontFamily(fonts, i, &family);
    IDWriteFontFamily_GetFirstMatchingFont(family, 400, 5, 0, &font);
    IDWriteFont_CreateFontFace(font, &face);
    UINT16 map[8], ids[16], heb[16];
    DWRITE_SHAPING_TEXT_PROPERTIES tp[8];
    DWRITE_SHAPING_GLYPH_PROPERTIES gp[16];
    FLOAT adv[16];
    DWRITE_GLYPH_OFFSET off[16];
    HRESULT few = IDWriteTextAnalyzer_GetGlyphs(a, L"abc", 3, face, FALSE, FALSE, &latin, L"de-de", NULL, NULL, NULL, 0, 2, map, tp, ids, gp, &n);
    HRESULT g = IDWriteTextAnalyzer_GetGlyphs(a, L"abc", 3, face, FALSE, FALSE, &latin, L"de-de", NULL, NULL, NULL, 0, 16, map, tp, ids, gp, &n);
    HRESULT p = IDWriteTextAnalyzer_GetGlyphPlacements(a, L"abc", map, tp, 3, ids, gp, n, face, 20, FALSE, FALSE, &latin, L"de-de", NULL, NULL, 0, adv, off);
    UINT32 cps[] = {'a', 'b', 'c', 0x5D0, 0x5D1};
    UINT16 plain[5];
    IDWriteFontFace_GetGlyphIndices(face, cps, 5, plain);
    float w = 0;
    for (i = 0; i < n; i++) w += adv[i];
    printf("glyphen 0x%lx 0x%lx 0x%lx %u karte %u%u%u gleich %d anfang %d breite %d", few, g, p, n, map[0], map[1], map[2],
           !memcmp(ids, plain, 6), gp[1].isClusterStart, w > 15 && w < 60);
    IDWriteTextAnalyzer_GetGlyphs(a, L"\x05D0\x05D1", 2, face, FALSE, TRUE, &other, L"he", NULL, NULL, NULL, 0, 16, map, tp, heb, gp, &n);
    printf(", hebraeisch %u %d", n, heb[0] == plain[3] && heb[1] == plain[4]);
    IDWriteTextAnalyzer_GetGdiCompatibleGlyphPlacements(a, L"abc", map, tp, 3, ids, gp, 3, face, 20, 1, NULL, FALSE, FALSE, FALSE, &latin, L"de-de",
                                                        NULL, NULL, 0, adv, off);
    printf(", ganze punkte %d", adv[0] == floorf(adv[0]) && adv[0] > 0);
    IDWriteTextAnalyzer_QueryInterface(a, &IID_IDWriteTextAnalyzer1, (void **)&a1);
    DWRITE_SCRIPT_PROPERTIES sp;
    IDWriteTextAnalyzer1_GetScriptProperties(a1, latin, &sp);
    IDWriteTextAnalyzer1_GetTextComplexity(a1, L"xyz", 3, face, &simple, &n, plain);
    FLOAT wide[3];
    DWRITE_GLYPH_OFFSET wo[3];
    UINT16 one[] = {0, 1, 2};
    IDWriteTextAnalyzer1_ApplyCharacterSpacing(a1, 1, 2, 0, 3, 3, one, adv, off, gp, wide, wo);
    printf(", %.4s %u, einfach %d %u, gesperrt %d %d\n", (char *)&sp.isoScriptCode, sp.isoScriptNumber, simple == 0 || simple == 1, n,
           NEAR_TO(wide[1], adv[1] + 3), NEAR_TO(wo[1].advanceOffset, off[1].advanceOffset + 1));
    IDWriteTextAnalyzer1_Release(a1);
    IDWriteFontFace_Release(face);
    IDWriteFont_Release(font);
    IDWriteFontFamily_Release(family);
    IDWriteFontCollection_Release(fonts);
    printf("frei %lu\n", IDWriteTextAnalyzer_Release(a));
}

/* ---- Direct2D auf ein WIC-Bild ---- */
static DWORD px[60][200];
static int ink(int l, int t, int r, int b, DWORD mask) {
    int n = 0;
    for (int y = t; y < b; y++)
        for (int x = l; x < r; x++) n += (px[y][x] & mask) != mask;
    return n;
}
static void painting(void) {
    ID2D1Factory *d = NULL;
    IWICImagingFactory *w = NULL;
    IWICBitmap *bmp = NULL;
    ID2D1RenderTarget *t = NULL;
    ID2D1SolidColorBrush *black = NULL, *red = NULL;
    D2D1_RENDER_TARGET_PROPERTIES p = {0};
    D2D1_COLOR_F white = {1, 1, 1, 1}, k = {0, 0, 0, 1}, rd = {1, 0, 0, 1};
    D2D1_RECT_F box = {0, 0, 200, 60};
    WICRect all = {0, 0, 200, 60};
    CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&w);
    IWICImagingFactory_CreateBitmap(w, 200, 60, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad, &bmp);
    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, &IID_ID2D1Factory, NULL, (void **)&d);
    d->lpVtbl->CreateWicBitmapRenderTarget(d, bmp, &p, &t);
    t->lpVtbl->CreateSolidColorBrush(t, &k, NULL, &black);
    t->lpVtbl->CreateSolidColorBrush(t, &rd, NULL, &red);
    IDWriteTextFormat_SetTextAlignment(fmt, DWRITE_TEXT_ALIGNMENT_TRAILING);
    t->lpVtbl->BeginDraw(t);
    t->lpVtbl->Clear(t, &white);
    t->lpVtbl->DrawText(t, L"Hallo", 5, fmt, &box, (ID2D1Brush *)black, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
    HRESULT e = t->lpVtbl->EndDraw(t, NULL, NULL);
    IWICBitmap_CopyPixels(bmp, &all, 800, sizeof px, (BYTE *)px);
    printf("gemalt 0x%lx rechts %d links %d", e, ink(120, 0, 200, 40, 0xffffff) > 50, ink(0, 0, 100, 60, 0xffffff));
    IDWriteTextFormat_SetTextAlignment(fmt, DWRITE_TEXT_ALIGNMENT_LEADING);
    IDWriteTextLayout *l = make(L"Hallo Welt", 60, 60);
    IDWriteTextLayout_SetWordWrapping(l, DWRITE_WORD_WRAPPING_NO_WRAP);
    IDWriteTextLayout_SetUnderline(l, TRUE, RANGE(0, 5));
    IDWriteTextLayout_SetDrawingEffect(l, (IUnknown *)red, RANGE(0, 5));
    t->lpVtbl->BeginDraw(t);
    t->lpVtbl->Clear(t, &white);
    t->lpVtbl->DrawTextLayout(t, (D2D1_POINT_2F){10, 10}, l, (ID2D1Brush *)black, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    e = t->lpVtbl->EndDraw(t, NULL, NULL);
    IWICBitmap_CopyPixels(bmp, &all, 800, sizeof px, (BYTE *)px);
    /* Pinsel als Zeichenwirkung: rote Schrift behält ihren vollen Rotanteil */
    printf(", satz 0x%lx rot %d nur rot %d schwarz %d beschnitten %d\n", e, ink(10, 10, 50, 50, 0xff) > 50, !ink(10, 10, 50, 50, 0xff0000),
           ink(55, 10, 70, 50, 0xff0000) > 5, !ink(71, 0, 200, 60, 0xffffff) && !ink(0, 0, 10, 60, 0xffffff));
    IDWriteTextLayout_Release(l);
    FREE(black);
    FREE(red);
    FREE(t);
    IWICBitmap_Release(bmp);
    IWICImagingFactory_Release(w);
    FREE(d);
}

int main(void) {
    CoInitialize(NULL);
    HRESULT a = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, &IID_IDWriteFactory, (IUnknown **)&f);
    HRESULT b = IDWriteFactory_CreateTextFormat(f, L"Segoe UI", NULL, 400, 0, 5, 20, L"de-de", &fmt);
    printf("fabrik 0x%lx 0x%lx\n", a, b);
    formats();
    wrapping();
    aligning();
    trimming();
    ranges();
    hits();
    analysis();
    painting();
    printf("am Ende %lu\n", IDWriteTextFormat_Release(fmt));
    return 0;
}
