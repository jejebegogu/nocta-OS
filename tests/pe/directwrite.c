/* DirectWrite: Systemschriften finden, Schriftdatei lesen, Zeichen und Maße, Ersatzschrift */
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <dwrite_3.h>
#include <stdio.h>

static WCHAR name[128];

int main(void) {
    IDWriteFactory *f = NULL;
    HRESULT hr = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, &IID_IDWriteFactory, (IUnknown **)&f);
    printf("fabrik %#lx\n", hr);
    if (FAILED(hr)) return 1;
    IDWriteFontCollection *c = NULL;
    hr = IDWriteFactory_GetSystemFontCollection(f, &c, FALSE);
    UINT32 n = IDWriteFontCollection_GetFontFamilyCount(c), i = 0;
    BOOL da = FALSE;
    printf("sammlung %#lx, mehrere %d\n", hr, n > 1);
    hr = IDWriteFontCollection_FindFamilyName(c, L"dejavu sans", &i, &da);
    printf("gefunden %#lx %d\n", hr, da);
    if (!da) return 1;
    BOOL quatsch = TRUE;
    UINT32 j = 0;
    IDWriteFontCollection_FindFamilyName(c, L"Gibt es nicht", &j, &quatsch);
    printf("quatsch %d %#x\n", quatsch, j);

    IDWriteFontFamily *fam = NULL;
    IDWriteFontCollection_GetFontFamily(c, i, &fam);
    IDWriteLocalizedStrings *namen = NULL;
    IDWriteFontFamily_GetFamilyNames(fam, &namen);
    IDWriteLocalizedStrings_GetString(namen, 0, name, 128);
    printf("familie %ls\n", name);
    IDWriteFont *font = NULL;
    hr = IDWriteFontFamily_GetFirstMatchingFont(fam, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, &font);
    printf("fett %#lx %d\n", hr, IDWriteFont_GetWeight(font));

    IDWriteFontFace *face = NULL;
    hr = IDWriteFont_CreateFontFace(font, &face);
    DWRITE_FONT_METRICS m;
    IDWriteFontFace_GetMetrics(face, &m);
    UINT32 zeichen[2] = {'A', 0x10FFFD};
    UINT16 glyph[2] = {0, 0};
    IDWriteFontFace_GetGlyphIndices(face, zeichen, 2, glyph);
    DWRITE_GLYPH_METRICS gm;
    IDWriteFontFace_GetDesignGlyphMetrics(face, glyph, 1, &gm, FALSE);
    printf("schnitt %#lx, em %u, A %d, fehlt %u, breite %d\n", hr, m.designUnitsPerEm, glyph[0] != 0, glyph[1], gm.advanceWidth > 0);

    /* Der Weg, auf dem Programme an die Schriftdatei kommen */
    UINT32 dateien = 1, len = 0;
    IDWriteFontFile *datei = NULL;
    IDWriteFontFace_GetFiles(face, &dateien, &datei);
    const void *key = NULL;
    UINT32 klen = 0;
    IDWriteFontFile_GetReferenceKey(datei, &key, &klen);
    IDWriteFontFileLoader *lader = NULL;
    IDWriteFontFile_GetLoader(datei, &lader);
    IDWriteLocalFontFileLoader *lokal = NULL;
    hr = IDWriteFontFileLoader_QueryInterface(lader, &IID_IDWriteLocalFontFileLoader, (void **)&lokal);
    IDWriteLocalFontFileLoader_GetFilePathLengthFromKey(lokal, key, klen, &len);
    IDWriteLocalFontFileLoader_GetFilePathFromKey(lokal, key, klen, name, 128);
    printf("pfad %#lx, laenge stimmt %d, datei da %d\n", hr, len == (UINT32)lstrlenW(name), GetFileAttributesW(name) != INVALID_FILE_ATTRIBUTES);
    IDWriteFontFileStream *strom = NULL;
    IDWriteLocalFontFileLoader_CreateStreamFromKey(lokal, key, klen, &strom);
    UINT64 groesse = 0;
    IDWriteFontFileStream_GetFileSize(strom, &groesse);
    const void *stueck = NULL;
    void *ctx = NULL;
    hr = IDWriteFontFileStream_ReadFileFragment(strom, &stueck, 0, 4, &ctx);
    printf("strom %#lx, kopf %d, gross %d\n", hr, stueck && *(const DWORD *)stueck == 0x00000100, groesse > 1000);
    IDWriteFontFileStream_ReleaseFileFragment(strom, ctx);
    hr = IDWriteFontFileStream_ReadFileFragment(strom, &stueck, groesse, 4, &ctx);
    printf("hinter dem Ende abgelehnt %d\n", FAILED(hr));

    /* Der Weg von Chromium: Verweis auf die Datei, daraus eine Schriftseite der dritten Fassung */
    IDWriteFactory3 *f3 = NULL;
    IDWriteFactory_QueryInterface(f, &IID_IDWriteFactory3, (void **)&f3);
    IDWriteFontFaceReference *verweis = NULL, *zweiter = NULL;
    hr = IDWriteFactory3_CreateFontFaceReference_(f3, datei, 0, DWRITE_FONT_SIMULATIONS_NONE, &verweis);
    IDWriteFontFace3 *f3face = NULL;
    HRESULT hr2 = IDWriteFontFaceReference_CreateFontFace(verweis, &f3face);
    printf("verweis %#lx %#lx, lokal %d, gross %d\n", hr, hr2, IDWriteFontFaceReference_GetLocality(verweis) == DWRITE_LOCALITY_LOCAL,
           IDWriteFontFaceReference_GetFileSize(verweis) == groesse);
    IDWriteFontFace3_GetFontFaceReference(f3face, &zweiter);
    INT32 schritt = 0;
    IDWriteFontFace3_GetDesignGlyphAdvances(f3face, 1, glyph, &schritt, FALSE);
    printf("gleich %d, fett %d, schritt %d, A da %d, fest %d, farbig %d, paletten %u\n", IDWriteFontFaceReference_Equals(verweis, zweiter),
           IDWriteFontFace3_GetWeight(f3face), schritt == (INT32)gm.advanceWidth, IDWriteFontFace3_HasCharacter(f3face, 'A'),
           IDWriteFontFace3_IsMonospacedFont(f3face), IDWriteFontFace3_IsColorFont(f3face), IDWriteFontFace3_GetColorPaletteCount(f3face));
    DWRITE_RENDERING_MODE1 modus = 0;
    DWRITE_GRID_FIT_MODE raster = 0;
    hr = IDWriteFontFace3_GetRecommendedRenderingMode(f3face, 12.0f, 96.0f, 96.0f, NULL, FALSE, DWRITE_OUTLINE_THRESHOLD_ANTIALIASED,
                                                      DWRITE_MEASURING_MODE_NATURAL, NULL, &modus, &raster);
    IDWriteFontSet *satz = NULL;
    printf("modus %#lx %d %d, schriftsatz %#lx\n", hr, modus, raster, IDWriteFactory3_GetSystemFontSet(f3, &satz));
    IDWriteFontFaceReference_Release(zweiter);
    IDWriteFontFaceReference_Release(verweis);
    IDWriteFontFace3_Release(f3face);
    IDWriteFactory3_Release(f3);

    IDWriteFontFileStream_Release(strom);
    IDWriteLocalFontFileLoader_Release(lokal);
    IDWriteFontFileLoader_Release(lader);
    IDWriteFontFile_Release(datei);
    IDWriteFontFace_Release(face);
    IDWriteFont_Release(font);
    IDWriteLocalizedStrings_Release(namen);
    IDWriteFontFamily_Release(fam);
    IDWriteFontCollection_Release(c);
    IDWriteFactory_Release(f);
    printf("ende\n");
    return 0;
}
