# The .rpm for Fedora, openSUSE and RHEL: the folder that linux/build.sh made, with its own Qt. linux/rpm.sh gives `app_version`, `ready` (the root of
# the package), `bundled` and `commit_day`.
#
# Its own Qt, and not the distribution's: the window uses a part of Qt that belongs to one minor version, so with the distribution's each update of
# Qt would be held up until there is a new package of ours.
%global app_id io.github.dogusp.asya-for-git
%global debug_package %{nil}
%global _build_id_links none
# The files are finished: nothing is stripped, compiled or moved.
%global __os_install_post %{nil}
%global __provides_exclude_from ^/opt/asya-for-git/
%global __requires_exclude ^(%{bundled})[.]so
%global _binary_payload w19.zstdio

Name:           asya-for-git
Version:        %{app_version}
Release:        1
Summary:        Desktop client for Git repositories
# Asya for Git, its fonts, and Qt. The licences of every part are in /opt/asya-for-git/licences.
License:        GPL-3.0-or-later AND Ubuntu-font-1.0 AND LGPL-3.0-only
URL:            https://github.com/dogusp/asya-git
ExclusiveArch:  x86_64
# `merge-tree --write-tree` (docs/ARCHITECTURE.md §5). Fedora and openSUSE both have this name.
Requires:       git-core >= 2.39
Requires:       ca-certificates
Requires:       hicolor-icon-theme
Recommends:     git-lfs
Recommends:     openssh-clients
Recommends:     xdg-desktop-portal
Provides:       bundled(qt6-qtbase) = 6.12.1
Provides:       bundled(qt6-qtdeclarative) = 6.12.1
Provides:       bundled(qt6-qtsvg) = 6.12.1

%description
Shows what you changed, lets you choose what goes into a commit, down to single
lines, and takes you through branches, history, pull requests and conflicts. It
works with GitHub, GitLab and Bitbucket, on their own servers too, and with
every other Git remote.

It uses the Git of this computer, so hooks, signing and your settings work as
in the terminal. No telemetry, no ads, no server of ours.

This package brings its own Qt in /opt/asya-for-git. It does not update itself:
the app tells you when there is a new version.

%install
cp -a %{ready}/. %{buildroot}/
install -Dm644 /src/CHANGELOG.md -t %{buildroot}%{_docdir}/asya-for-git

# Repositories, settings and sign-ins are the user's: nothing here touches them when the package goes.

%files
%license /opt/asya-for-git/licences
%dir /opt/asya-for-git
/opt/asya-for-git/bin
/opt/asya-for-git/lib
/opt/asya-for-git/plugins
/opt/asya-for-git/qml
/opt/asya-for-git/share
%{_bindir}/asya-for-git
%{_datadir}/applications/%{app_id}.desktop
%{_datadir}/metainfo/%{app_id}.metainfo.xml
%{_datadir}/icons/hicolor/scalable/apps/%{app_id}.svg
%doc %{_docdir}/asya-for-git

%changelog
* %{commit_day} dogusp <dogusp@users.noreply.github.com> - %{app_version}-1
- What is new in this version: CHANGELOG.md in the documentation of this package
