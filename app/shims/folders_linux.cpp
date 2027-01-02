// Linux: the portal has the dialog, and `src/picking.rs` asks it.
#include "asya-for-git/shims/folders.h"

namespace asyaforgit {

bool askForPath(int, bool, const QString&, const QString&)
{
    return false;
}

} // namespace asyaforgit
