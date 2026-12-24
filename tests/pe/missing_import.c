/* Ruft eine (noch) nicht implementierte Funktion auf: nocta-pe muss klar abbrechen. */
#include <windows.h>
#include <stdio.h>
int main(void) {
    printf("vor dem Aufruf\n");
    fflush(stdout);
    GetTapeStatus(NULL);
    printf("nach dem Aufruf (darf nicht erscheinen)\n");
    return 0;
}
