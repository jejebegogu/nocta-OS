/* Ruft eine (noch) nicht implementierte Funktion auf: nocta-pe muss klar abbrechen. */
#include <windows.h>
#include <stdio.h>
int main(void) {
    printf("vor dem Aufruf\n");
    fflush(stdout);
    Beep(440, 100);
    printf("nach dem Aufruf (darf nicht erscheinen)\n");
    return 0;
}
