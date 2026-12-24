**A first test version of Cove for Windows.** It opens PDFs, photos, SVG drawings and Markdown on 64-bit Windows 10 and 11, and lets you mark them up. For the Mac app, see the [latest release](https://github.com/AOE-234/cove/releases/latest).

It passes its tests on GitHub's machines, which run Windows Server 2022 and 2025. We have not tried it on Windows 10 or 11 itself, and know of nobody who has used it on a PC of their own yet. **Keep a copy of every file that matters while you try it.**

Changes to a PDF, and turning, cropping or color changes to most photos, are saved by themselves into the file you opened. **File > Revert To** brings back earlier versions. Save Markdown with **Ctrl+S**. Markup on a photo or an SVG is kept only if you export or save a copy.

How fast it is on Windows is not proven: there are only single measurements, from machines without a graphics card. Tell us how it feels on yours.

### Install it

1. Download **Cove.Setup.exe** below and open it.
2. Windows does not know the program yet, because it has no paid signature. If it says **Windows protected your PC**, choose **More info**, then **Run anyway**.
3. Choose **Install**. Cove needs no administrator. Windows' **Settings > Apps > Installed apps** (**Apps & features** on Windows 10) removes it. Your settings, signatures and earlier versions of edited files stay; the [README](https://github.com/AOE-234/cove/tree/windows#privacy) says how to delete them.

### Tell us how it goes

[Open an issue](https://github.com/AOE-234/cove/issues/new?title=Windows%3A%20) for anything that goes wrong. Say what you did, what happened, and which Windows and PC you have. Please do not attach a file that holds other people's names or work. [Known limits](https://github.com/AOE-234/cove/tree/windows#known-limits) lists what we know already.

### Check the download

In PowerShell, `Get-FileHash Cove.Setup.exe` shows a long number. Capitals aside, it should be the one in **SHA256SUMS.txt**. GitHub built this very file from the public source and signed a record of that: `gh attestation verify Cove.Setup.exe --repo AOE-234/cove` checks it.

The [source](https://github.com/AOE-234/cove/tree/windows) is on the branch `windows`, under the AGPL 3.0 or later. **Licenses.txt** has the licenses of everything built in.
