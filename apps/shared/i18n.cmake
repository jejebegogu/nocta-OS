# Übersetzungen (D-158) in ein Programm einbetten: nocta_i18n(ziel)
set(NOCTA_I18N_DIR "${CMAKE_CURRENT_LIST_DIR}/../../i18n")
function(nocta_i18n target)
    qt_add_resources(${target} "i18n" PREFIX "/i18n" BASE "${NOCTA_I18N_DIR}"
        FILES "${NOCTA_I18N_DIR}/apps.json" "${NOCTA_I18N_DIR}/shell.json" "${NOCTA_I18N_DIR}/system.json")
    target_include_directories(${target} PRIVATE "${NOCTA_I18N_DIR}/../apps/shared")
endfunction()
