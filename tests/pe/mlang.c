// Codepages umsetzen und erkennen: CMultiLanguage (IMultiLanguage3) und mlang.dll
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <initguid.h>
#include <mlang.h>
#include <stdio.h>

DEFINE_GUID(KLASSE, 0x275c23e2, 0x3747, 0x11d0, 0x9f, 0xea, 0x00, 0xaa, 0x00, 0x3f, 0x86, 0x46);
DEFINE_GUID(DREI, 0x4e5868ab, 0xb157, 0x4623, 0x9a, 0xcc, 0x6a, 0x1d, 0x9c, 0xae, 0xbe, 0x04);

typedef HRESULT(WINAPI *Verfuegbar)(DWORD, DWORD);

int main(void) {
    CoInitialize(NULL);
    IMultiLanguage3 *m = NULL;
    HRESULT hr = CoCreateInstance(&KLASSE, NULL, CLSCTX_INPROC_SERVER, &DREI, (void **)&m);
    printf("dienst %lx %d\n", hr, m != NULL);
    if (!m) return 1;
    MIMECPINFO p[2];
    hr = IMultiLanguage3_GetCodePageInfo(m, 1252, 0x409, p);
    printf("seite %lx %u %ls %d\n", hr, p[0].uiCodePage, p[0].wszWebCharset, (int)sizeof(MIMECPINFO));
    printf("fehlt %lx\n", IMultiLanguage3_GetCodePageInfo(m, 932, 0x409, p));
    BSTR name = SysAllocString(L"utf-8");
    MIMECSETINFO set;
    hr = IMultiLanguage3_GetCharsetInfo(m, name, &set);
    printf("name %lx %ls %u\n", hr, set.wszCharset, set.uiInternetEncoding);

    char utf8[] = "\xC3\xA4\xE2\x82\xAC" "ab";
    UINT src = 7, dst = 0;
    WCHAR w[16] = {0};
    hr = IMultiLanguage3_ConvertStringToUnicode(m, NULL, 65001, utf8, &src, NULL, &dst);
    printf("zu_unicode %lx %u | ", hr, dst);
    src = 5;
    dst = 4;
    hr = IMultiLanguage3_ConvertStringToUnicode(m, NULL, 65001, utf8, &src, w, &dst);
    printf("%lx %u %u %x %x\n", hr, src, dst + 2, w[0], w[1]);
    WCHAR quelle[] = {0xE4, 0x20AC, 'x', 0x4E2D, 0};
    char aus[32] = {0};
    src = (UINT)-1;
    dst = sizeof aus;
    hr = IMultiLanguage3_ConvertStringFromUnicode(m, NULL, 1252, quelle, &src, aus, &dst);
    printf("von_unicode %lx %u %x %x %x %x\n", hr, dst, (BYTE)aus[0], (BYTE)aus[1], (BYTE)aus[2], (BYTE)aus[3]);
    ZeroMemory(aus, sizeof aus);
    src = 1;
    dst = sizeof aus;
    hr = IMultiLanguage3_ConvertStringFromUnicodeEx(m, NULL, 20127, quelle + 1, &src, aus, &dst, MLCONVCHARF_NCR_ENTITIZE, NULL);
    printf("ersatz %lx %s\n", hr, aus);
    src = 1;
    hr = IMultiLanguage3_ConvertStringToUnicode(m, NULL, 932, utf8, &src, NULL, &dst);
    printf("unbekannt %lx %u\n", hr, dst);

    DetectEncodingInfo info[4];
    INT len = 7, n = 4;
    hr = IMultiLanguage3_DetectInputCodepage(m, 0, 0, utf8, &len, info, &n);
    printf("erkannt %lx %d %u\n", hr, n, info[0].nCodePage);

    BSTR tag = NULL;
    LCID lcid = 0;
    hr = IMultiLanguage3_GetRfc1766FromLcid(m, 0x409, &tag);
    printf("sprache %lx %ls | ", hr, tag);
    SysReAllocString(&tag, L"de");
    hr = IMultiLanguage3_GetLcidFromRfc1766(m, &lcid, tag);
    printf("%lx %lx\n", hr, lcid);

    IEnumCodePage *e = NULL;
    IMultiLanguage3_EnumCodePages(m, 0, 0x409, &e);
    ULONG got = 0;
    hr = IEnumCodePage_Next(e, 2, p, &got);
    printf("aufzaehlung %lx %lu %u %u | ", hr, got, p[0].uiCodePage, p[1].uiCodePage);
    MIMECPINFO viele[8];
    hr = IEnumCodePage_Next(e, 8, viele, &got);
    printf("%lx %lu\n", hr, got);
    IEnumCodePage_Release(e);
    IEnumRfc1766 *t = NULL;
    RFC1766INFO r;
    IMultiLanguage3_EnumRfc1766(m, 0x409, &t);
    hr = IEnumRfc1766_Next(t, 1, &r, &got);
    printf("sprachen %d\n", hr == S_OK && r.lcid && r.wszRfc1766[0] && r.wszLocaleName[0]);
    IEnumRfc1766_Release(t);

    IMLangConvertCharset *c = NULL;
    hr = IMultiLanguage3_CreateConvertCharset(m, 65001, 1200, 0, &c);
    src = 5;
    dst = 16;
    HRESULT h2 = IMLangConvertCharset_DoConversionToUnicode(c, utf8, &src, w, &dst);
    UINT von = 0, nach = 0;
    IMLangConvertCharset_GetSourceCodePage(c, &von);
    IMLangConvertCharset_GetDestinationCodePage(c, &nach);
    printf("wandler %lx %lx %u | %u %u\n", hr, h2, dst, von, nach);
    IMLangConvertCharset_Release(c);

    IStream *ein = NULL, *raus = NULL;
    CreateStreamOnHGlobal(NULL, TRUE, &ein);
    CreateStreamOnHGlobal(NULL, TRUE, &raus);
    LARGE_INTEGER null = {0};
    IStream_Write(ein, "a\xC3\xA4" "b", 4, NULL);
    IStream_Seek(ein, null, STREAM_SEEK_SET, NULL);
    hr = IMultiLanguage3_ConvertStringInIStream(m, NULL, 0, NULL, 65001, 20127, ein, raus);
    IStream_Seek(raus, null, STREAM_SEEK_SET, NULL);
    ZeroMemory(aus, sizeof aus);
    IStream_Read(raus, aus, sizeof aus - 1, &got);
    printf("strom %lx %lu %s\n", hr, got, aus);
    IStream_Release(ein);
    IStream_Release(raus);

    UINT ziele[2] = {0};
    n = 2;
    hr = IMultiLanguage3_DetectOutboundCodePage(m, 0, quelle, 4, NULL, 0, ziele, (UINT *)&n, NULL);
    printf("ziel %lx %d %u %u\n", hr, n, ziele[0], ziele[1]);
    Verfuegbar f = (Verfuegbar)(void *)GetProcAddress(LoadLibraryW(L"mlang.dll"), "IsConvertINetStringAvailable");
    printf("dll %lx %lx\n", f(65001, 1200), f(932, 1200));
    printf("frei %lu\n", IMultiLanguage3_Release(m));
    return 0;
}
