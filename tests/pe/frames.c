/* 3D-Ränder, Standardsymbole, Fokusrahmen und DIB-Kopien (user32/gdi32). */
#define OEMRESOURCE
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int fehler = 0;
#define PRUEFE(c) do { if (!(c)) { printf("FEHLER Zeile %d: %s\n", __LINE__, #c); fehler = 1; } } while (0)

int main(void) {
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP bmp = CreateCompatibleBitmap(dc, 40, 30);
    SelectObject(dc, bmp);
    RECT all = {0, 0, 40, 30};
    FillRect(dc, &all, (HBRUSH)GetStockObject(BLACK_BRUSH));

    RECT r = {0, 0, 20, 20};
    PRUEFE(DrawEdge(dc, &r, EDGE_RAISED, BF_RECT | BF_MIDDLE | BF_ADJUST));
    PRUEFE(r.left == 2 && r.top == 2 && r.right == 18 && r.bottom == 18);
    PRUEFE(GetPixel(dc, 0, 0) == GetSysColor(COLOR_3DLIGHT));
    PRUEFE(GetPixel(dc, 19, 19) == GetSysColor(COLOR_3DDKSHADOW));
    PRUEFE(GetPixel(dc, 10, 10) == GetSysColor(COLOR_BTNFACE));
    RECT s = {20, 0, 40, 20};
    PRUEFE(DrawEdge(dc, &s, EDGE_SUNKEN, BF_LEFT | BF_TOP));
    PRUEFE(GetPixel(dc, 25, 0) == GetSysColor(COLOR_BTNSHADOW));
    PRUEFE(GetPixel(dc, 25, 19) == RGB(0, 0, 0)); /* unten nicht gezeichnet */
    printf("rand=%s\n", fehler ? "FEHLER" : "ok");

    RECT b = {0, 0, 16, 16};
    PRUEFE(DrawFrameControl(dc, &b, DFC_BUTTON, DFCS_BUTTONCHECK | DFCS_CHECKED));
    int dunkel = 0;
    for (int y = 3; y < 13; y++)
        for (int x = 3; x < 13; x++)
            if (GetPixel(dc, x, y) == GetSysColor(COLOR_BTNTEXT)) dunkel++;
    PRUEFE(dunkel > 5); /* Haken sichtbar */
    RECT c = {20, 0, 36, 16};
    PRUEFE(DrawFrameControl(dc, &c, DFC_CAPTION, DFCS_CAPTIONCLOSE));
    PRUEFE(GetPixel(dc, 28, 8) == GetSysColor(COLOR_BTNTEXT));
    PRUEFE(!DrawFrameControl(dc, &c, 99, 0));
    printf("symbole=%s\n", fehler ? "FEHLER" : "ok");

    COLORREF vorher = GetPixel(dc, 22, 22);
    RECT f = {22, 22, 32, 28};
    PRUEFE(DrawFocusRect(dc, &f));
    PRUEFE(GetPixel(dc, 22, 22) == (vorher ^ 0xFFFFFF));
    DrawFocusRect(dc, &f);
    PRUEFE(GetPixel(dc, 22, 22) == vorher);
    PRUEFE(InvertRect(dc, &f));
    PRUEFE(GetPixel(dc, 25, 25) == (vorher ^ 0xFFFFFF));
    printf("fokus=%s\n", fehler ? "FEHLER" : "ok");

    /* GetDIBits: erst nur Kopf, dann 24 Bit unten-nach-oben */
    SetPixel(dc, 1, 29, RGB(10, 20, 30));
    BITMAPINFO bi;
    memset(&bi, 0, sizeof bi);
    bi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    PRUEFE(GetDIBits(dc, bmp, 0, 30, NULL, &bi, DIB_RGB_COLORS));
    PRUEFE(bi.bmiHeader.biWidth == 40 && bi.bmiHeader.biHeight == 30 && bi.bmiHeader.biBitCount == 32);
    bi.bmiHeader.biBitCount = 24;
    bi.bmiHeader.biCompression = BI_RGB;
    static unsigned char px[120 * 30];
    PRUEFE(GetDIBits(dc, bmp, 0, 30, px, &bi, DIB_RGB_COLORS) == 30);
    PRUEFE(px[3] == 30 && px[4] == 20 && px[5] == 10); /* Zeile 0 = unterste, Pixel 1, BGR */
    /* SetDIBits: Pixel ändern und zurückschreiben */
    px[3] = 200; px[4] = 100; px[5] = 50;
    PRUEFE(SetDIBits(dc, bmp, 0, 30, px, &bi, DIB_RGB_COLORS) == 30);
    PRUEFE(GetPixel(dc, 1, 29) == RGB(50, 100, 200));
    printf("dibits=%s\n", fehler ? "FEHLER" : "ok");
    HBITMAP obm = LoadBitmapW(NULL, MAKEINTRESOURCEW(OBM_CLOSE));
    BITMAP bm;
    PRUEFE(obm && GetObjectW(obm, sizeof bm, &bm) && bm.bmWidth == 16 && bm.bmHeight == 14);
    PRUEFE(LoadBitmapW(NULL, MAKEINTRESOURCEW(OBM_DNARROW)) != NULL);
    BITMAP kb = {0};
    HBITMAP kasten = LoadBitmapW(NULL, MAKEINTRESOURCEW(OBM_CHECKBOXES));
    PRUEFE(kasten && GetObjectW(kasten, sizeof kb, &kb) && kb.bmWidth == 52 && kb.bmHeight == 39);
    UINT routing = 99;
    PRUEFE(SystemParametersInfoW(0x201C, 0, &routing, 0) && routing == 2); /* SPI_GETMOUSEWHEELROUTING */
    printf("systembitmaps=%s\n", fehler ? "FEHLER" : "ok");
    printf("fertig\n");
    DeleteDC(dc);
    DeleteObject(bmp);
    return fehler;
}
