# Virtual display

How Remote Connect adds a display that isn't a physical monitor, so you can stream a PC with no monitor or add another screen.

## Use it

1. In Remote Connect, open **Settings**, show the advanced settings and choose **Install** beside **Virtual display driver**. Windows asks for an administrator once. Nobody may be connected.
2. In a session, the dashboard's owner adds the display from the monitor menu. It appears there beside the physical monitors.

To delete a virtual display, choose the trash icon on its row twice. **Let the dashboard add virtual displays** turns this off for the dashboard. **Uninstall** removes the driver. Lowering the maximum access offers to remove it too.

## The driver

The installer includes [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) (MIT, catalog signed by SignPath Foundation) from the pinned engine's `backend/installer/drivers/vdd`, but doesn't install it. Updates never ask about it or change it. How it is installed safely is in [security](security.md#virtual-display-driver).

Remote Connect writes the driver's `vdd_settings.xml` only to add a mode the driver doesn't list, such as a custom refresh rate. It then says the PC needs a restart, after which the mode can be applied. It never asks the driver to reload, because the driver's `RELOAD_DRIVER` control crashes it.

## Turning it on and off

- Turning it on attaches the virtual monitor to the desktop, to the right of the others, at 1920 × 1080, 2560 × 1440 or 3840 × 2160 and 60, 120 or 144 Hz.
- Turning it off detaches it, like **Disconnect this display** in Windows. It can't be turned off while it is the only display on.
- Both are ordinary display settings of the signed-in user. They need no administrator and no driver restart.
- The new monitor is detached right after installation, so installing adds no screen.

The engine sees it like any other display. Remote Connect reads Windows' display list again at every health report, every five seconds and right after a change, and the engine looks up the display at every switch. No restart is needed.

## Size and orientation

A size chosen in the session is the size of the stream. On a virtual display the owner's choice also changes the display itself, to any width and height from 480 to 4096 pixels, in landscape or portrait. A physical monitor is never changed.

Relative mouse movement stops at the edge of the streamed display, and switching displays leaves the pointer where it is.

## Requests from the dashboard

The request is the viewer line `virtual on WIDTHxHEIGHT@HZ` or `virtual off`. It never reaches the engine.

The server passes it on only from the owner, only when the session may switch displays, only for a mode the PC offers, and at most every two seconds. Remote Connect then checks again:

- the session's `displays` permission, after this PC's own limit
- the switch in `virtual-display.json`, read at launch, so a later edit of the file can't allow more
- that the driver is installed and connections aren't blocked
- that no other change is in progress

The health report has `virtualDisplay` only when the driver is installed, the switch is on and connections aren't blocked.

## Remove it by hand

Uninstalling Remote Connect removes the driver it installed, its folder in Program Files and `C:\VirtualDisplayDriver`, if an administrator owns that folder and only the driver's settings file is in it. A driver installed some other way stays.

To remove one yourself, open **Display adapters** in Device Manager, right-click **Virtual Display Driver**, choose **Uninstall device** and select the option to remove the driver. Or, in an administrator terminal:

```sh
pnputil /enum-devices /class Display
pnputil /remove-device <instance id>
pnputil /enum-drivers
pnputil /delete-driver oemNN.inf /uninstall /force
```

The instance id is the Virtual Display Driver's, and `oemNN.inf` is the driver whose original name is `mttvdd.inf`. Then delete `C:\VirtualDisplayDriver` if it exists.
