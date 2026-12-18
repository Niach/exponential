"""#EDE-366: a fullscreen SDL2 "game" for tests/pointer_keep_sdl.rs.

`python3 -I sdl_game.py <plain|relative>`: a fullscreen-desktop window
filled red on the first display. `relative` turns on SDL's relative mouse
mode (Wayland: a pointer lock + relative pointer; X11: a grab, warps and
XInput2 raw motion) and prints every motion's `rel <dx> <dy>`. It prints
`ready` once drawn and quits when stdin closes.
"""
import ctypes, os, select, sys

sdl = ctypes.CDLL("libSDL2-2.0.so.0")
sdl.SDL_CreateWindow.restype = ctypes.c_void_p
sdl.SDL_CreateWindow.argtypes = [ctypes.c_char_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_uint32]
sdl.SDL_GetWindowSurface.restype = ctypes.c_void_p
sdl.SDL_GetWindowSurface.argtypes = [ctypes.c_void_p]
sdl.SDL_FillRect.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32]
sdl.SDL_UpdateWindowSurface.argtypes = [ctypes.c_void_p]
sdl.SDL_GetError.restype = ctypes.c_char_p
sdl.SDL_GetCurrentVideoDriver.restype = ctypes.c_char_p

SDL_INIT_VIDEO = 0x20
SDL_WINDOW_FULLSCREEN_DESKTOP = 0x1001
SDL_WINDOWPOS_UNDEFINED_DISPLAY0 = 0x1FFF0000
SDL_MOUSEMOTION = 0x400


def fail(what):
    print(f"error {what}: {sdl.SDL_GetError().decode()}", flush=True)
    sys.exit(1)


mode = sys.argv[1] if len(sys.argv) > 1 else "plain"
if sdl.SDL_Init(SDL_INIT_VIDEO) != 0:
    fail("init")
print(f"driver {sdl.SDL_GetCurrentVideoDriver().decode()}", flush=True)
window = sdl.SDL_CreateWindow(b"sdl-game", SDL_WINDOWPOS_UNDEFINED_DISPLAY0, SDL_WINDOWPOS_UNDEFINED_DISPLAY0, 640, 480, SDL_WINDOW_FULLSCREEN_DESKTOP)
if not window:
    fail("window")


def draw():
    surface = sdl.SDL_GetWindowSurface(window)
    if not surface:
        fail("surface")
    sdl.SDL_FillRect(surface, None, 0xFFFF0000)
    sdl.SDL_UpdateWindowSurface(window)


draw()
if mode == "relative" and sdl.SDL_SetRelativeMouseMode(1) != 0:
    fail("relative mode")
print("ready", flush=True)
event = (ctypes.c_uint8 * 64)()
while True:
    while sdl.SDL_PollEvent(ctypes.byref(event)):
        kind = int.from_bytes(bytes(event[0:4]), "little")
        if kind == SDL_MOUSEMOTION and mode == "relative":
            dx = int.from_bytes(bytes(event[28:32]), "little", signed=True)
            dy = int.from_bytes(bytes(event[32:36]), "little", signed=True)
            print(f"rel {dx} {dy}", flush=True)
        elif kind == 0x200:  # SDL_WINDOWEVENT: redraw on any change
            draw()
    ready, _, _ = select.select([sys.stdin], [], [], 0.01)
    if ready and not os.read(sys.stdin.fileno(), 64):
        break
sdl.SDL_Quit()
