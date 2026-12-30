import QtQuick
Panel { id: p; property string path; property string placeholder; Area { width: parent.width; path: p.path; placeholder: p.placeholder } }
