// Windows: IFileOpenDialog (https://learn.microsoft.com/windows/win32/shell/common-file-dialog). It runs in a loop of its own, so it gets a thread
// with an apartment of its own, and ours goes on. Our window is its owner: it is disabled while the dialog is open.
#include "asya-for-git/shims/desktop.h"
#include "asya-for-git/shims/folders.h"

#include <QtCore/QDir>

#include <thread>

#include <qt_windows.h>

#include <shobjidl.h>
#include <wrl/client.h>

#include "asya-for-git/src/bridge/folder_picker.cxxqt.h"

namespace asyaforgit {

namespace {

using Microsoft::WRL::ComPtr;

// The path, or an empty text if the user chose none.
HRESULT choose(HWND owner, bool isProgram, const std::wstring& title, const std::wstring& start, QString& chosen)
{
    ComPtr<IFileOpenDialog> dialog;
    HRESULT result = CoCreateInstance(CLSID_FileOpenDialog, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&dialog));
    if (FAILED(result))
        return result;
    FILEOPENDIALOGOPTIONS options = 0;
    result = dialog->GetOptions(&options);
    if (SUCCEEDED(result))
        result = dialog->SetOptions(options | (isProgram ? FOS_FILEMUSTEXIST : FOS_PICKFOLDERS) | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR);
    if (FAILED(result))
        return result;
    if (isProgram) {
        const COMDLG_FILTERSPEC programs = { L"Programs", L"*.exe" };
        dialog->SetFileTypes(1, &programs);
    }
    dialog->SetTitle(title.c_str());
    ComPtr<IShellItem> folder;
    if (SUCCEEDED(SHCreateItemFromParsingName(start.c_str(), nullptr, IID_PPV_ARGS(&folder))))
        dialog->SetFolder(folder.Get());

    result = dialog->Show(owner);
    if (result == HRESULT_FROM_WIN32(ERROR_CANCELLED))
        return S_OK;
    ComPtr<IShellItem> item;
    if (SUCCEEDED(result))
        result = dialog->GetResult(&item);
    PWSTR path = nullptr;
    if (SUCCEEDED(result))
        result = item->GetDisplayName(SIGDN_FILESYSPATH, &path);
    if (SUCCEEDED(result)) {
        chosen = QString::fromWCharArray(path);
        CoTaskMemFree(path);
    }
    return result;
}

} // namespace

bool askForPath(int number, bool isProgram, const QString& title, const QString& start)
{
    QWindow* window = mainWindow();
    const HWND owner = window == nullptr ? nullptr : reinterpret_cast<HWND>(window->winId());
    std::thread([number, isProgram, owner, title = title.toStdWString(), start = QDir::toNativeSeparators(start).toStdWString()] {
        QString chosen;
        HRESULT result = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if (SUCCEEDED(result)) {
            result = choose(owner, isProgram, title, start, chosen);
            CoUninitialize();
        }
        pathAnswered(number, chosen, FAILED(result));
    }).detach();
    return true;
}

} // namespace asyaforgit
