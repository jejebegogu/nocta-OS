/* MSXML 6: XML-Dokumente als Baum (IXMLDOMDocument3), XPath, Laden und Speichern */
#define COBJMACROS
#include <windows.h>
#include <msxml6.h>
#include <stdio.h>
#include <string.h>

static const CLSID DOCUMENT = {0x88d96a05, 0xf192, 0x11d4, {0xa6, 0x5f, 0x00, 0x40, 0x96, 0x32, 0x51, 0xe5}};
static const IID NODE = {0x2933bf80, 0x7b36, 0x11d2, {0xb2, 0x0e, 0x00, 0xc0, 0x4f, 0x98, 0x3e, 0x60}};
static const IID DOC2 = {0x2933bf95, 0x7b36, 0x11d2, {0xb2, 0x0e, 0x00, 0xc0, 0x4f, 0x98, 0x3e, 0x60}};
static const IID ELEMENT = {0x2933bf86, 0x7b36, 0x11d2, {0xb2, 0x0e, 0x00, 0xc0, 0x4f, 0x98, 0x3e, 0x60}};

static VARIANT text(const WCHAR *s)
{
    VARIANT v;
    VariantInit(&v);
    V_VT(&v) = VT_BSTR;
    V_BSTR(&v) = SysAllocString(s);
    return v;
}
/* BSTR ausgeben (Zeilenenden sichtbar) und freigeben */
static void show(const char *what, HRESULT hr, BSTR s)
{
    char out[2000];
    int i;
    out[0] = 0;
    if (s) WideCharToMultiByte(CP_UTF8, 0, s, -1, out, sizeof out, NULL, NULL);
    printf("%s %lx ", what, (unsigned long)hr);
    for (i = 0; out[i]; i++) {
        if (out[i] == '\r') printf("\\r");
        else if (out[i] == '\n') printf("\\n");
        else putchar(out[i]);
    }
    printf("\n");
    SysFreeString(s);
}
static void show_node(const char *what, IXMLDOMNode *n)
{
    BSTR s = NULL;
    HRESULT hr = n ? IXMLDOMNode_get_xml(n, &s) : 1;
    show(what, hr, s);
}

int main(void)
{
    IXMLDOMDocument2 *d, *other;
    IXMLDOMElement *root, *e;
    IXMLDOMNode *n, *m, *back;
    IXMLDOMNodeList *l;
    IXMLDOMNamedNodeMap *a;
    IXMLDOMParseError *pe;
    IXMLDOMText *t;
    IStream *st;
    VARIANT v, none;
    VARIANT_BOOL ok;
    HRESULT hr;
    CLSID id;
    BSTR s, q;
    WCHAR path[MAX_PATH];
    LONG i, k;
    FILE *f;

    CoInitialize(NULL);
    hr = CLSIDFromProgID(L"Msxml2.DOMDocument.6.0", &id);
    printf("Name %lx %d\n", (unsigned long)hr, !memcmp(&id, &DOCUMENT, 16));
    hr = CoCreateInstance(&DOCUMENT, NULL, CLSCTX_INPROC_SERVER, &NODE, (void **)&n);
    printf("neu %lx\n", (unsigned long)hr);
    if (hr) return 1;
    hr = IXMLDOMNode_QueryInterface(n, &DOC2, (void **)&d);
    printf("Dokument %lx %lu\n", (unsigned long)hr, IXMLDOMNode_Release(n));

    /* Lesen */
    s = SysAllocString(L"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<v xmlns:n='u:n'>\n  <p id='1' art='a&amp;b'> eins </p>"
                       L"<p id='2'>zwei<b/></p><n:q/><!--k--></v>");
    hr = IXMLDOMDocument2_loadXML(d, s, &ok);
    printf("laden %lx %d\n", (unsigned long)hr, ok);
    SysFreeString(s);
    s = NULL; hr = IXMLDOMDocument2_get_xml(d, &s); show("xml", hr, s);
    IXMLDOMDocument2_get_documentElement(d, &root);
    IXMLDOMElement_get_childNodes(root, &l);
    IXMLDOMNodeList_get_length(l, &k);
    printf("Kinder %ld", k);
    while (IXMLDOMNodeList_nextNode(l, &n) == S_OK) {
        DOMNodeType kind;
        IXMLDOMNode_get_nodeType(n, &kind);
        IXMLDOMNode_get_nodeName(n, &s);
        printf(" %d:%ls", kind, s);
        SysFreeString(s);
        IXMLDOMNode_Release(n);
    }
    printf("\n");
    IXMLDOMNodeList_Release(l);

    q = SysAllocString(L"/v/p[@id='1']");
    hr = IXMLDOMDocument2_selectSingleNode(d, q, &n);
    SysFreeString(q);
    printf("Suche %lx\n", (unsigned long)hr);
    s = NULL; hr = IXMLDOMNode_get_text(n, &s); show("Text", hr, s);
    hr = IXMLDOMNode_QueryInterface(n, &ELEMENT, (void **)&e);
    q = SysAllocString(L"art");
    VariantInit(&v);
    hr = IXMLDOMElement_getAttribute(e, q, &v);
    printf("Attribut %lx %d %ls\n", (unsigned long)hr, V_VT(&v), V_BSTR(&v));
    VariantClear(&v);
    SysFreeString(q);
    /* Gewöhnlicher Text statt BSTR, am Anfang eines Speicherblocks: davor liegt nichts Lesbares */
    {
        WCHAR *bare = VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        lstrcpyW(bare, L"id");
        hr = IXMLDOMElement_getAttribute(e, bare, &v);
        printf("ohne Länge %lx %ls\n", (unsigned long)hr, V_BSTR(&v));
        VariantClear(&v);
    }
    q = SysAllocString(L"nichts");
    hr = IXMLDOMElement_getAttribute(e, q, &v);
    printf("keins %lx %d\n", (unsigned long)hr, V_VT(&v));
    SysFreeString(q);
    q = SysAllocString(L"neu");
    V_VT(&v) = VT_I4;
    V_I4(&v) = 42;
    hr = IXMLDOMElement_setAttribute(e, q, v);
    SysFreeString(q);
    printf("setzen %lx\n", (unsigned long)hr);
    IXMLDOMElement_get_attributes(e, &a);
    IXMLDOMNamedNodeMap_get_length(a, &i);
    printf("Attribute %ld\n", i);
    IXMLDOMNamedNodeMap_Release(a);
    IXMLDOMElement_Release(e);
    show_node("Knoten", n);

    /* Namensräume in der Suche */
    q = SysAllocString(L"//x:q");
    hr = IXMLDOMDocument2_selectNodes(d, q, &l);
    printf("ohne Präfix %lx\n", (unsigned long)hr);
    s = SysAllocString(L"SelectionNamespaces");
    v = text(L"xmlns:x='u:n'");
    hr = IXMLDOMDocument2_setProperty(d, s, v);
    VariantClear(&v);
    SysFreeString(s);
    k = 0;
    IXMLDOMDocument2_selectNodes(d, q, &l);
    IXMLDOMNodeList_get_length(l, &k);
    printf("mit Präfix %lx %ld\n", (unsigned long)hr, k);
    IXMLDOMNodeList_Release(l);
    SysFreeString(q);

    /* Ändern: Element anlegen, vor das erste setzen, altes entfernen */
    s = SysAllocString(L"x");
    IXMLDOMDocument2_createElement(d, s, &e);
    SysFreeString(s);
    s = SysAllocString(L"a<b");
    IXMLDOMElement_put_text(e, s);
    SysFreeString(s);
    V_VT(&v) = VT_DISPATCH;
    V_DISPATCH(&v) = (IDispatch *)n;
    back = NULL;
    hr = IXMLDOMElement_insertBefore(root, (IXMLDOMNode *)e, v, &back);
    printf("einfügen %lx %d\n", (unsigned long)hr, back == (IXMLDOMNode *)e);
    if (back) IXMLDOMNode_Release(back);
    hr = IXMLDOMElement_removeChild(root, n, NULL);
    printf("entfernen %lx\n", (unsigned long)hr);
    VariantInit(&none);
    hr = IXMLDOMElement_insertBefore(root, n, none, NULL);
    printf("anhängen %lx\n", (unsigned long)hr);
    hr = IXMLDOMNode_appendChild(n, (IXMLDOMNode *)root, NULL);
    printf("Schleife %lx\n", (unsigned long)hr);
    IXMLDOMNode_Release(n);
    IXMLDOMElement_Release(e);
    v = text(L"element");
    s = SysAllocString(L"y:z");
    q = SysAllocString(L"u:y");
    hr = IXMLDOMDocument2_createNode(d, v, s, q, &n);
    printf("Knoten %lx\n", (unsigned long)hr);
    VariantClear(&v);
    SysFreeString(s);
    SysFreeString(q);
    IXMLDOMElement_appendChild(root, n, NULL);
    s = SysAllocString(L"grün");
    IXMLDOMDocument2_createTextNode(d, s, &t);
    SysFreeString(s);
    IXMLDOMNode_appendChild(n, (IXMLDOMNode *)t, NULL);
    s = NULL; hr = IXMLDOMText_substringData(t, 1, 2, &s); show("Stück", hr, s);
    IXMLDOMText_Release(t);
    IXMLDOMNode_get_parentNode(n, &m);
    IXMLDOMNode_Release(n);
    show_node("Baum", m);
    IXMLDOMNode_Release(m);

    /* Speichern und wieder laden: Strom, Datei, Bytes in einem anderen Dokument */
    CreateStreamOnHGlobal(NULL, TRUE, &st);
    V_VT(&v) = VT_UNKNOWN;
    V_UNKNOWN(&v) = (IUnknown *)st;
    hr = IXMLDOMDocument2_save(d, v);
    IStream_Seek(st, (LARGE_INTEGER){{0}}, STREAM_SEEK_SET, NULL);
    CoCreateInstance(&DOCUMENT, NULL, CLSCTX_INPROC_SERVER, &DOC2, (void **)&other);
    i = IXMLDOMDocument2_load(other, v, &ok);
    printf("Strom %lx %lx %d\n", (unsigned long)hr, (unsigned long)i, ok);
    IStream_Release(st);
    GetTempPathW(MAX_PATH, path);
    lstrcatW(path, L"nocta-xml-test.xml");
    v = text(path);
    hr = IXMLDOMDocument2_save(other, v);
    i = IXMLDOMDocument2_load(d, v, &ok);
    printf("Datei %lx %lx %d\n", (unsigned long)hr, (unsigned long)i, ok);
    f = _wfopen(path, L"rb");
    if (f) {
        char b[60];
        size_t got = fread(b, 1, sizeof b - 1, f);
        b[got] = 0;
        printf("Anfang %.38s\n", b);
        fclose(f);
    }
    DeleteFileW(path);
    i = IXMLDOMDocument2_load(d, v, &ok);
    VariantClear(&v);
    IXMLDOMDocument2_get_parseError(d, &pe);
    IXMLDOMParseError_get_errorCode(pe, &k);
    printf("fehlt %lx %d %lx\n", (unsigned long)i, ok, (unsigned long)k);
    IXMLDOMParseError_Release(pe);

    /* Fehler im Text */
    s = SysAllocString(L"<a>\n <b></a>");
    hr = IXMLDOMDocument2_loadXML(d, s, &ok);
    SysFreeString(s);
    IXMLDOMDocument2_get_parseError(d, &pe);
    IXMLDOMParseError_get_errorCode(pe, &k);
    IXMLDOMParseError_get_line(pe, &i);
    printf("kaputt %lx %d %lx Zeile %ld\n", (unsigned long)hr, ok, (unsigned long)k, i);
    IXMLDOMParseError_Release(pe);

    /* Bytes als Base64 */
    s = SysAllocString(L"b");
    IXMLDOMDocument2_createElement(d, s, &e);
    SysFreeString(s);
    s = SysAllocString(L"bin.base64");
    hr = IXMLDOMElement_put_dataType(e, s);
    SysFreeString(s);
    V_VT(&v) = VT_ARRAY | VT_UI1;
    V_ARRAY(&v) = SafeArrayCreateVector(VT_UI1, 0, 5);
    memcpy(V_ARRAY(&v)->pvData, "Nocta", 5);
    i = IXMLDOMElement_put_nodeTypedValue(e, v);
    VariantClear(&v);
    s = NULL; IXMLDOMElement_get_text(e, &s); show("Base64", hr | i, s);
    hr = IXMLDOMElement_get_nodeTypedValue(e, &v);
    printf("Bytes %lx %x %.5s\n", (unsigned long)hr, V_VT(&v), (char *)V_ARRAY(&v)->pvData);
    VariantClear(&v);
    IXMLDOMElement_Release(e);
    IXMLDOMElement_Release(root);
    printf("Ende %lu", IXMLDOMDocument2_Release(d));
    printf(" %lu\n", IXMLDOMDocument2_Release(other));
    return 0;
}
