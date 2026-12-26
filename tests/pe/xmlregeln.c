/* MSXML 6: Umwandlungen (XSLT) und Prüfung gegen XML-Schemas */
#define COBJMACROS
#include <windows.h>
#include <msxml6.h>
#include <stdio.h>
#include <string.h>

static const CLSID DOCUMENT = {0x88d96a05, 0xf192, 0x11d4, {0xa6, 0x5f, 0x00, 0x40, 0x96, 0x32, 0x51, 0xe5}};
static const IID DOC2 = {0x2933bf95, 0x7b36, 0x11d2, {0xb2, 0x0e, 0x00, 0xc0, 0x4f, 0x98, 0x3e, 0x60}};
static const IID TEMPLATE = {0x2933bf93, 0x7b36, 0x11d2, {0xb2, 0x0e, 0x00, 0xc0, 0x4f, 0x98, 0x3e, 0x60}};
static const IID COLLECTION2 = {0x50ea08b0, 0xdd1b, 0x4664, {0x9a, 0x50, 0xc2, 0xf4, 0x0f, 0x4b, 0xd7, 0x9a}};

static const WCHAR STYLE[] =
    L"<xsl:stylesheet version='1.0' xmlns:xsl='http://www.w3.org/1999/XSL/Transform'>"
    L"<xsl:output method='xml' encoding='UTF-8'/><xsl:param name='wer' select=\"'niemand'\"/><xsl:param name='an'/>"
    L"<xsl:template match='/a'><r><xsl:if test='$an'><xsl:value-of select='$wer'/></xsl:if>"
    L"<xsl:for-each select='b'><xsl:sort select='.'/><c n='{position()}'><xsl:value-of select='.'/></c></xsl:for-each></r></xsl:template>"
    L"</xsl:stylesheet>";
static const WCHAR SCHEMA[] =
    L"<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema' xmlns:z='u:z' targetNamespace='u:a' elementFormDefault='qualified'>"
    L"<xs:import namespace='u:z'/><xs:element name='a'><xs:complexType><xs:sequence>"
    L"<xs:element name='b' type='z:kurz' maxOccurs='unbounded'/></xs:sequence>"
    L"<xs:attribute name='n' type='xs:unsignedByte' use='required'/></xs:complexType></xs:element></xs:schema>";
static const WCHAR TYPES[] =
    L"<xs:schema xmlns:xs='http://www.w3.org/2001/XMLSchema' targetNamespace='u:z'><xs:simpleType name='kurz'>"
    L"<xs:restriction base='xs:string'><xs:maxLength value='4'/><xs:pattern value='[a-z\\u00FC]+'/></xs:restriction></xs:simpleType></xs:schema>";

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
static IXMLDOMDocument2 *document(const WCHAR *xml)
{
    IXMLDOMDocument2 *d = NULL;
    VARIANT_BOOL ok = 0;
    BSTR s = SysAllocString(xml);
    CoCreateInstance(&DOCUMENT, NULL, CLSCTX_INPROC_SERVER, &DOC2, (void **)&d);
    if (d && xml) {
        IXMLDOMDocument2_put_async(d, VARIANT_FALSE);
        IXMLDOMDocument2_loadXML(d, s, &ok);
        if (!ok) printf("nicht geladen\n");
    }
    SysFreeString(s);
    return d;
}
static VARIANT object(void *p)
{
    VARIANT v;
    VariantInit(&v);
    V_VT(&v) = VT_DISPATCH;
    V_DISPATCH(&v) = (IDispatch *)p;
    return v;
}
static void check(const char *what, IXMLDOMDocument2 *d)
{
    IXMLDOMParseError *pe = NULL;
    LONG code = 0;
    BSTR s = NULL;
    HRESULT hr = IXMLDOMDocument2_validate(d, &pe);
    if (pe) {
        IXMLDOMParseError_get_errorCode(pe, &code);
        IXMLDOMParseError_get_reason(pe, &s);
        IXMLDOMParseError_Release(pe);
    }
    printf("%s %lx %lx %s\n", what, (unsigned long)hr, (unsigned long)code, s ? "Grund" : "-");
    SysFreeString(s);
}

int main(void)
{
    IXMLDOMDocument2 *d, *style, *to, *a, *z;
    IXMLDOMSchemaCollection2 *c = NULL;
    IXSLTemplate *t = NULL;
    IXSLProcessor *p = NULL;
    IStream *st;
    VARIANT v;
    VARIANT_BOOL ok;
    HRESULT hr;
    CLSID id;
    BSTR s, q;
    LONG n;
    ULONG got = 0;
    LARGE_INTEGER zero = {{0}};
    char bytes[300] = "";

    CoInitialize(NULL);
    d = document(L"<a><b>zwei</b><b>eins</b></a>");
    style = document(STYLE);

    /* transformNode und transformNodeToObject */
    s = NULL; hr = IXMLDOMDocument2_transformNode(d, (IXMLDOMNode *)style, &s); show("Text", hr, s);
    to = document(NULL);
    hr = IXMLDOMDocument2_transformNodeToObject(d, (IXMLDOMNode *)style, object(to));
    s = NULL; IXMLDOMDocument2_get_xml(to, &s); show("Baum", hr, s);

    /* Vorlage mit Prozessor und Parametern */
    hr = CLSIDFromProgID(L"Msxml2.XSLTemplate.6.0", &id);
    hr |= CoCreateInstance(&id, NULL, CLSCTX_INPROC_SERVER, &TEMPLATE, (void **)&t);
    printf("Vorlage %lx %lx\n", (unsigned long)hr, (unsigned long)IXSLTemplate_createProcessor(t, &p));
    hr = IXSLTemplate_putref_stylesheet(t, (IXMLDOMNode *)style);
    hr |= IXSLTemplate_createProcessor(t, &p);
    IXSLProcessor_get_readyState(p, &n);
    printf("Prozessor %lx %ld", (unsigned long)hr, n);
    hr = IXSLProcessor_put_input(p, object(d));
    IXSLProcessor_get_readyState(p, &n);
    printf(" %lx %ld\n", (unsigned long)hr, n);
    s = SysAllocString(L"wer");
    q = SysAllocString(L"");
    VariantInit(&v);
    V_VT(&v) = VT_BSTR;
    V_BSTR(&v) = SysAllocString(L"J\u00fcrgen");
    hr = IXSLProcessor_addParameter(p, s, v, q);
    VariantClear(&v);
    SysFreeString(s);
    s = SysAllocString(L"an");
    V_VT(&v) = VT_BOOL;
    V_BOOL(&v) = VARIANT_TRUE;
    hr |= IXSLProcessor_addParameter(p, s, v, NULL);
    ok = 0;
    n = IXSLProcessor_transform(p, &ok);
    printf("umwandeln %lx %lx %d\n", (unsigned long)hr, (unsigned long)n, ok);
    VariantInit(&v);
    hr = IXSLProcessor_get_output(p, &v);
    show("Ergebnis", hr, V_VT(&v) == VT_BSTR ? V_BSTR(&v) : NULL);
    V_VT(&v) = VT_BOOL;
    V_BOOL(&v) = VARIANT_FALSE;
    IXSLProcessor_addParameter(p, s, v, q);
    SysFreeString(s);
    SysFreeString(q);
    CreateStreamOnHGlobal(NULL, TRUE, &st);
    hr = IXSLProcessor_put_output(p, object(st));
    n = IXSLProcessor_transform(p, &ok);
    IStream_Seek(st, zero, STREAM_SEEK_SET, NULL);
    IStream_Read(st, bytes, sizeof bytes - 1, &got);
    printf("Strom %lx %lx %s\n", (unsigned long)hr, (unsigned long)n, bytes);
    IXSLProcessor_Release(p);
    printf("Strom frei %d\n", IStream_Release(st) == 0);
    printf("Vorlage frei %lu\n", IXSLTemplate_Release(t));

    /* Was die Umwandlung nicht kann, ist ein Fehler */
    IXMLDOMDocument2_Release(style);
    style = document(L"<x:stylesheet version='1.0' xmlns:x='http://www.w3.org/1999/XSL/Transform'><x:import href='q'/></x:stylesheet>");
    s = NULL; hr = IXMLDOMDocument2_transformNode(d, (IXMLDOMNode *)style, &s); show("unbekannt", hr, s);
    IXMLDOMDocument2_Release(d);

    /* Schemas, die sich aufeinander beziehen */
    hr = CLSIDFromProgID(L"Msxml2.XMLSchemaCache.6.0", &id);
    hr |= CoCreateInstance(&id, NULL, CLSCTX_INPROC_SERVER, &id, (void **)&c); /* wie der Dienst von Office: Klasse als Schnittstelle */
    {
        IXMLDOMSchemaCollection2 *same = NULL;
        hr |= IXMLDOMSchemaCollection2_QueryInterface(c, &COLLECTION2, (void **)&same);
        IXMLDOMSchemaCollection2_Release(same);
    }
    a = document(SCHEMA);
    z = document(TYPES);
    s = SysAllocString(L"u:a");
    q = SysAllocString(L"u:z");
    printf("Sammlung %lx falsch %lx", (unsigned long)hr, (unsigned long)IXMLDOMSchemaCollection2_add(c, q, object(a)));
    hr = IXMLDOMSchemaCollection2_add(c, s, object(a));
    printf(" erstes %lx unvollständig %lx", (unsigned long)hr, (unsigned long)IXMLDOMSchemaCollection2_validate(c));
    hr = IXMLDOMSchemaCollection2_add(c, q, object(z));
    IXMLDOMSchemaCollection2_get_length(c, &n);
    printf(" zweites %lx alle %lx Zahl %ld\n", (unsigned long)hr, (unsigned long)IXMLDOMSchemaCollection2_validate(c), n);
    SysFreeString(s);
    SysFreeString(q);
    s = NULL; hr = IXMLDOMSchemaCollection2_get_namespaceURI(c, 1, &s); show("Name", hr, s);

    d = document(L"<a xmlns='u:a' n='7'><b>gr\u00fcn</b></a>");
    check("ohne Schema", d);
    hr = IXMLDOMDocument2_putref_schemas(d, object(c));
    VariantInit(&v);
    n = IXMLDOMDocument2_get_schemas(d, &v);
    printf("Schemas %lx %lx %d\n", (unsigned long)hr, (unsigned long)n, V_VT(&v));
    VariantClear(&v);
    check("gültig", d);
    /* Beim Laden gilt das Schema gleich mit */
    s = SysAllocString(L"<a xmlns='u:a' n='7'><b>zu lang</b></a>");
    hr = IXMLDOMDocument2_loadXML(d, s, &ok);
    printf("laden %lx %d", (unsigned long)hr, ok);
    IXMLDOMDocument2_put_validateOnParse(d, VARIANT_FALSE);
    hr = IXMLDOMDocument2_loadXML(d, s, &ok);
    printf(" ohne Prüfung %lx %d\n", (unsigned long)hr, ok);
    SysFreeString(s);
    check("zu lang", d);
    s = SysAllocString(L"<a xmlns='u:a' n='7'><c/></a>");
    IXMLDOMDocument2_loadXML(d, s, &ok);
    SysFreeString(s);
    check("fremd", d);
    s = SysAllocString(L"<a xmlns='u:a'><b>gut</b></a>");
    IXMLDOMDocument2_loadXML(d, s, &ok);
    SysFreeString(s);
    check("Attribut fehlt", d);
    IXMLDOMDocument2_Release(d);
    printf("Sammlung frei %lu\n", IXMLDOMSchemaCollection2_Release(c));
    return 0;
}
