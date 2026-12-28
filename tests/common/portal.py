"""A desktop portal that shares a test picture without asking, for `tests/portal.rs`.

Run it on a bus of its own. The picture goes through the PipeWire of the session.
"""
import os, re, socket, subprocess, sys, time
import dbus, dbus.lowlevel, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

NAME, PATH, CAST = "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.ScreenCast"
OPTIONS = {"AvailableCursorModes": dbus.UInt32(3), "AvailableSourceTypes": dbus.UInt32(7), "version": dbus.UInt32(5)}


class Handle(dbus.service.Object):
    @dbus.service.method("org.freedesktop.portal.Request")
    def Close(self): pass


class Session(dbus.service.Object):
    @dbus.service.method("org.freedesktop.portal.Session")
    def Close(self): pass


class Portal(dbus.service.Object):
    def __init__(self, bus, node):
        super().__init__(bus, PATH)
        self.bus, self.node, self.handles, self.watches = bus, node, [], []
        self.last = None

    def answer(self, sender, options, results):
        path = f"{PATH}/request/{sender[1:].replace('.', '_')}/{options['handle_token']}"
        self.handles.append(Handle(self.bus, path))
        # Only to who asked, like the real one. WebRTC doesn't hear it otherwise.
        response = dbus.lowlevel.SignalMessage(path, "org.freedesktop.portal.Request", "Response")
        response.append(dbus.UInt32(0), dbus.Dictionary(results, signature="sv"), signature="ua{sv}")
        response.set_destination(sender)
        GLib.timeout_add(50, lambda: self.bus.send_message(response) and False)
        return dbus.ObjectPath(path)

    def end(self):
        """As when the shared window is closed."""
        path, sender = self.last
        closed = dbus.lowlevel.SignalMessage(path, "org.freedesktop.portal.Session", "Closed")
        closed.append(dbus.Dictionary({}, signature="sv"), signature="a{sv}")
        closed.set_destination(sender)
        self.bus.send_message(closed)

    @dbus.service.method(CAST, in_signature="a{sv}", out_signature="o", sender_keyword="sender")
    def CreateSession(self, options, sender=None):
        session = f"{PATH}/session/{sender[1:].replace('.', '_')}/{options['session_handle_token']}"
        self.handles.append(Session(self.bus, session))
        self.last = (session, sender)
        # WebRTC doesn't close its session but leaves the bus, which ends it as well.
        self.watches.append(self.bus.watch_name_owner(sender, lambda owner: owner or print("closed", flush=True)))
        return self.answer(sender, options, {"session_handle": session})

    @dbus.service.method(CAST, in_signature="oa{sv}", out_signature="o", sender_keyword="sender")
    def SelectSources(self, session, options, sender=None): return self.answer(sender, options, {})

    @dbus.service.method(CAST, in_signature="osa{sv}", out_signature="o", sender_keyword="sender")
    def Start(self, session, window, options, sender=None):
        stream = dbus.Struct((dbus.UInt32(self.node), dbus.Dictionary({"source_type": dbus.UInt32(1)}, signature="sv")), signature="ua{sv}")
        return self.answer(sender, options, {"streams": dbus.Array([stream], signature="(ua{sv})")})

    @dbus.service.method(CAST, in_signature="oa{sv}", out_signature="h")
    def OpenPipeWireRemote(self, session, options):
        remote = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        remote.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], "pipewire-0"))
        return dbus.types.UnixFd(remote)

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
    def Get(self, interface, name): return OPTIONS[name]

    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface): return OPTIONS


def find(name):
    for _ in range(50):
        listed = subprocess.run(["pw-cli", "ls", "Node"], capture_output=True, text=True).stdout
        for part in re.split(r"\n\s*(?=id \d+,)", listed):
            if name in part: return int(re.search(r"id (\d+),", part)[1])
        time.sleep(0.1)
    sys.exit("the picture never came up")


name = f"tessera-test-{os.getpid()}"
picture = subprocess.Popen(["gst-launch-1.0", "-q", "videotestsrc", "is-live=true", "!", "video/x-raw,format=BGRx,width=640,height=360,framerate=30/1", "!",
                            "pipewiresink", "mode=provide", f"stream-properties=p,media.class=Video/Source,node.name={name}"])
try:
    DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    portal = Portal(bus, find(name))
    owned = dbus.service.BusName(NAME, bus)
    print("ready", flush=True)
    # A line ends what is shared. The test itself ends with its side of the pipe.
    GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, lambda *_: (portal.end() or True) if sys.stdin.readline() else loop.quit())
    loop = GLib.MainLoop()
    loop.run()
finally:
    picture.terminate()
