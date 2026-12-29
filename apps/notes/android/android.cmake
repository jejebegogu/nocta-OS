# Penumbra als APK. Gleicher Quelltext wie am Laptop, dazu Stift, Ton und Dateien von Android.
find_package(Qt6 6.10 REQUIRED COMPONENTS Gui GuiPrivate Qml Quick QuickTemplates2 Svg)
qt_standard_project_setup(REQUIRES 6.10)
qt_policy(SET QTP0002 NEW)
set(PENUMBRA_VERSION "0.1" CACHE STRING "Angezeigte Version")
set(PENUMBRA_BUILD "1" CACHE STRING "Fortlaufende Nummer; Android nimmt nur größere als Update an")
set(PENUMBRA_FONTS "" CACHE STRING "Schriftdateien (Inter, JetBrains Mono)")

qt_add_executable(penumbra MANUAL_FINALIZATION main.cpp ${PARTS} device_android.cpp pdf_android.cpp sidebutton.h scratch_android.cpp ../shared/motion.h)
target_include_directories(penumbra PRIVATE ${CMAKE_CURRENT_SOURCE_DIR} ${CMAKE_CURRENT_SOURCE_DIR}/../shared)
file(GLOB QML_FILES RELATIVE ${CMAKE_CURRENT_SOURCE_DIR} CONFIGURE_DEPENDS qml/*.qml qml/*.js)
qt_add_resources(penumbra "qml" PREFIX "/" FILES ${QML_FILES})
qt_add_resources(penumbra "net" PREFIX "/" FILES symbols.net)
set(SHELL_DIR ${CMAKE_CURRENT_SOURCE_DIR}/../../shell)
file(GLOB DESIGN_FILES CONFIGURE_DEPENDS ${SHELL_DIR}/Nocta/Design/*)
qt_add_resources(penumbra "design" PREFIX "/nocta" BASE ${SHELL_DIR} FILES ${DESIGN_FILES})
foreach(f ${PENUMBRA_FONTS})
    get_filename_component(d ${f} DIRECTORY)
    get_filename_component(n ${f} NAME_WE)
    qt_add_resources(penumbra "font_${n}" PREFIX "/fonts" BASE ${d} FILES ${f})
endforeach()
include(${CMAKE_CURRENT_SOURCE_DIR}/../shared/i18n.cmake)
nocta_i18n(penumbra)
target_compile_definitions(penumbra PRIVATE NOCTA_QML_DIR="/nicht/da" NOCTA_SRC_QML_DIR="/nicht/da")
target_link_libraries(penumbra PRIVATE Qt6::Gui Qt6::GuiPrivate Qt6::Qml Qt6::Quick Qt6::QuickTemplates2 Qt6::Svg aaudio jnigraphics)
set_target_properties(penumbra PROPERTIES
    QT_ANDROID_PACKAGE_SOURCE_DIR ${CMAKE_CURRENT_SOURCE_DIR}/android
    QT_ANDROID_PACKAGE_NAME os.nocta.penumbra
    QT_ANDROID_APP_NAME Penumbra
    QT_ANDROID_VERSION_NAME ${PENUMBRA_VERSION}
    QT_ANDROID_VERSION_CODE ${PENUMBRA_BUILD}
    QT_ANDROID_MIN_SDK_VERSION 29
    QT_ANDROID_TARGET_SDK_VERSION 35
    QT_QML_IMPORT_PATH ${SHELL_DIR} # Nocta.Design braucht QtQuick.Templates
    QT_QML_ROOT_PATH ${CMAKE_CURRENT_SOURCE_DIR}/qml)
qt_finalize_executable(penumbra)
