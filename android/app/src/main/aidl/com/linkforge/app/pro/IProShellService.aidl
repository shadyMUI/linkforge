package com.linkforge.app.pro;

// Runs inside a Shizuku UserService process (UID 2000 or root).
interface IProShellService {
    // Shizuku calls this transaction when the service is removed.
    void destroy() = 16777114;

    // Start the Pro Mode shell server. Returns an empty string on success.
    String start(String token) = 1;
}
