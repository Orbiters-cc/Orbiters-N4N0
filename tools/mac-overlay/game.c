/* A game's window on the engine's real window server (wsd), with no game: what tools/mac-overlay/check.py lays the overlay over. It is full screen as VRChat is, holds
 * the pointer (relative mouse, its cursor hidden) while it has the keyboard, and shows pictures at the size the server tells its clients, at 60 a second, which the server
 * stretches over the screen as it does a game's.
 *
 * Usage: game SOCKET FOLDER      FOLDER has wheel.bgra, qm.bgra, none.bgra, beside.bgra, camera.bgra, larger.bgra of that size (the first line said is "size W H").
 * Commands on its standard input: show wheel|qm|none|beside|camera|larger, lock (the pointer confined to one pixel, as while playing and in the wheel), free (to nothing: the whole window, as
 * in the Quick Menu), stop (no more frames), go, window X Y W H (in pixels of the server), quit.
 * scene FPS still|slow|turn|fast|walk|nod: a room's wall with signs on it (wall.bgra, and blank.bgra with nothing written, both WALL_W x WALL_H, read at the first one), seen by a
 * camera that turns or walks as named, at FPS frames a second; the movement before it is finished first. text on|off: the signs are written on, or not. sky on|off: stars that
 * twinkle and a picture that moves, where no sign is (what a world has going on beside its words). Each frame has its number in
 * the squares at its bottom left, and poses.txt in FOLDER says of each number where the camera was. What is filmed can so be told frame by frame.
 * It says what it hears: focus 0|1, deactivated, key CODE DOWN, button N DOWN, resize W H, and every half second "shown N zero M" (frames macOS showed, and did not).
 * Built with the header of the engine's sources: cc -I <voile-lkd>/wsd. Nothing of it is in this repository.
 */
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>
#include "wsd_protocol.h"

#define WIN 1u
#define BUFFERS 3
static int sock;
static uint32_t width, height, stride; /* stride: a row's bytes, as a linear texture of Metal's takes them */
static uint8_t *pictures[6], *pixels[BUFFERS];
static int busy[BUFFERS], now_shown = 2, going = 1;
static uint64_t shown, zero, serial;

/* The wall of the scene, in pixels of its picture, and how many are a metre (lab_translate.rs has the same). */
#define WALL_W 4080
#define WALL_H 2040
#define WALL_M 340.0f
#define AWAY 3.0f
#define SQUARE 8
#define SCENE (-1)
static uint8_t *walls[2];
static int written = 1, sky = 0;
static uint64_t every = 16666667;
static struct { char kind[8], next[8]; double phase, last; } moves = {"still", "still", 0, 0};
static FILE *poses;

static uint64_t now_ns(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }
static void die(const char *why) { printf("failed %s (%d)\n", why, errno); exit(1); }

static void say(uint32_t type, const void *body, uint32_t n, int fd) {
  uint8_t bytes[sizeof(struct wsd_hdr) + WSD_MAX_PAYLOAD];
  struct wsd_hdr head = {type, n};
  memcpy(bytes, &head, sizeof head);
  if (n) memcpy(bytes + sizeof head, body, n);
  struct iovec part = {bytes, sizeof head + n};
  struct msghdr m = {.msg_iov = &part, .msg_iovlen = 1};
  char control[CMSG_SPACE(sizeof(int))];
  if (fd >= 0) {
    m.msg_control = control;
    m.msg_controllen = sizeof control;
    struct cmsghdr *c = CMSG_FIRSTHDR(&m);
    c->cmsg_level = SOL_SOCKET;
    c->cmsg_type = SCM_RIGHTS;
    c->cmsg_len = CMSG_LEN(sizeof(int));
    memcpy(CMSG_DATA(c), &fd, sizeof fd);
  }
  if (sendmsg(sock, &m, 0) <= 0) die("sendmsg");
}
static void flag(uint32_t type, uint32_t value) { struct wsd_window_flag f = {WIN, value}; say(type, &f, sizeof f, -1); }

static uint8_t *read_picture(const char *folder, const char *name) {
  char path[1024];
  snprintf(path, sizeof path, "%s/%s.bgra", folder, name);
  size_t size = (size_t)width * height * 4;
  uint8_t *out = malloc(size);
  int fd = open(path, O_RDONLY);
  if (fd < 0 || !out || read(fd, out, size) != (ssize_t)size) die(path);
  close(fd);
  return out;
}

static uint8_t *read_wall(const char *folder, const char *name) {
  uint32_t w = width, h = height;
  width = WALL_W; height = WALL_H;
  uint8_t *out = read_picture(folder, name);
  width = w; height = h;
  return out;
}

/* Where the camera is `phase` of the way (0 to 1) through a movement: yaw and pitch in radians, right and forward in metres. Every movement ends where it began. */
static double lasts(const char *kind) { return !strcmp(kind, "slow") ? 5.0 : !strcmp(kind, "turn") ? 2.4 : !strcmp(kind, "fast") ? 1.2 : !strcmp(kind, "walk") ? 4.0 : !strcmp(kind, "nod") ? 2.4 : 0; }
static void camera(float out[4]) {
  const double p = sin(moves.phase * 2 * M_PI), deg = M_PI / 180;
  memset(out, 0, 4 * sizeof *out);
  if (!strcmp(moves.kind, "slow")) out[0] = (float)(15 * deg * p);
  if (!strcmp(moves.kind, "turn")) out[0] = (float)(20 * deg * p);
  if (!strcmp(moves.kind, "fast")) out[0] = (float)(30 * deg * p);
  if (!strcmp(moves.kind, "nod")) { out[1] = (float)(10 * deg * p); out[0] = (float)(6 * deg * sin(moves.phase * 4 * M_PI)); }
  if (!strcmp(moves.kind, "walk")) { out[2] = (float)(0.7 * p); out[3] = (float)(0.4 * (1 - cos(moves.phase * 2 * M_PI))); }
}

/* What moves beside the signs, at a place of the wall's picture: stars, each twinkling at its own pace, and bands that slide in a picture above the signs; -1 where neither is. */
static int beside(int x, int y, double t) {
  if (!(y < 370 || (abs(y - WALL_H / 2) < 50 && x < 2950))) return -1;
  if (y > 60 && y < 360 && x > 1100 && x < 1640) return ((x * 2 + y + (int)(t * 160)) % 120) * 2;
  uint32_t h = (uint32_t)(x / 6) * 0x9e3779b1u ^ (uint32_t)(y / 6) * 0x85ebca77u;
  h = (h ^ (h >> 15)) * 0x2c1b3c6du;
  h ^= h >> 13;
  if (h % 150) return -1;
  return 140 + (int)(115 * sin(t * (1 + (h >> 12) % 7) + (double)(h >> 20)));
}

/* The wall as the camera sees it (60 degrees high, as VRChat's), into a buffer. */
static void draw_scene(uint8_t *to, uint64_t number) {
  const double t = (double)now_ns() / 1e9, dt = moves.last ? t - moves.last : 0, long_ = lasts(moves.kind);
  moves.last = t;
  if (long_ > 0) moves.phase += dt / long_;
  if (long_ == 0 || (moves.phase >= 1 && strcmp(moves.kind, moves.next))) { strcpy(moves.kind, moves.next); moves.phase = 0; }
  moves.phase -= floor(moves.phase);
  float c[4];
  camera(c);
  const float cy = cosf(c[0]), sy = sinf(c[0]), cp = cosf(c[1]), sp = sinf(c[1]), f = (float)height / 2 / tanf((float)M_PI / 6), away = AWAY - c[3];
  const uint8_t *wall = walls[!written];
  for (uint32_t y = 0; y < height; y++) {
    const float v = ((float)height / 2 - ((float)y + 0.5f)) / f, dy = v * cp + sp, dz = cp - v * sp;
    uint8_t *row = to + (size_t)y * stride;
    for (uint32_t x = 0; x < width; x++) {
      const float u = ((float)x + 0.5f - (float)width / 2) / f, z = dz * cy - u * sy;
      uint32_t px = 0xff2a2622u;
      if (z > 0.05f) {
        const float k = away / z, wx = (c[2] + (u * cy + dz * sy) * k) * WALL_M + WALL_W / 2 - 0.5f, wy = WALL_H / 2 - dy * k * WALL_M - 0.5f;
        if (wx >= 0 && wy >= 0 && wx < WALL_W - 1 && wy < WALL_H - 1) {
          const int ix = (int)wx, iy = (int)wy, ax = (int)((wx - (float)ix) * 256), ay = (int)((wy - (float)iy) * 256);
          const uint8_t *a = wall + ((size_t)iy * WALL_W + (size_t)ix) * 4, *b = a + WALL_W * 4;
          uint32_t out = 0xff000000u;
          for (int i = 0; i < 3; i++) out |= (uint32_t)(((a[i] * (256 - ax) + a[i + 4] * ax) * (256 - ay) + (b[i] * (256 - ax) + b[i + 4] * ax) * ay) >> 16) << (8 * i);
          const int lit = sky ? beside(ix, iy, t) : -1;
          px = lit < 0 ? out : 0xff000000u | (uint32_t)lit * 0x010101u;
        }
      }
      ((uint32_t *)row)[x] = px;
    }
  }
  /* its number: a white square, a black one, then 24 bits, the lowest first */
  for (uint32_t i = 0; i < 26; i++) {
    const uint32_t bit = i == 0 ? 1 : i == 1 ? 0 : (uint32_t)(number >> (i - 2)) & 1;
    for (uint32_t y = height - SQUARE; y < height; y++)
      for (uint32_t x = i * SQUARE; x < (i + 1) * SQUARE; x++) ((uint32_t *)(to + (size_t)y * stride))[x] = bit ? 0xffffffffu : 0xff000000u;
  }
  fprintf(poses, "%llu %.6f %.6f %.6f %.6f %d %.6f\n", (unsigned long long)number, c[0], c[1], c[2], c[3], written, t);
  fflush(poses);
}

static void attach(uint32_t i) {
  size_t size = (size_t)stride * height;
  char name[40];
  snprintf(name, sizeof name, "/orbo-%d-%u", getpid(), i);
  int fd = shm_open(name, O_CREAT | O_EXCL | O_RDWR, 0600);
  if (fd < 0) die("shm_open");
  shm_unlink(name);
  if (ftruncate(fd, (off_t)size)) die("ftruncate");
  pixels[i] = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
  if (pixels[i] == MAP_FAILED) die("mmap");
  struct wsd_buffer_attach a = {i + 1, width, height, stride, WSD_FMT_BGRA8, 0, 0, size};
  say(WSD_BUFFER_ATTACH, &a, sizeof a, fd);
}

static uint8_t in[1 << 16];
static size_t have;
/* Takes what the server said; returns 0 once it is gone. */
static int hear(void (*each)(uint32_t, const uint8_t *, uint32_t)) {
  struct pollfd p = {sock, POLLIN, 0};
  while (poll(&p, 1, 0) > 0) {
    ssize_t n = read(sock, in + have, sizeof in - have);
    if (n <= 0) return 0;
    have += (size_t)n;
    struct wsd_hdr h;
    while (have >= sizeof h && (memcpy(&h, in, sizeof h), have >= sizeof h + h.len)) {
      each(h.type, in + sizeof h, h.len);
      memmove(in, in + sizeof h + h.len, have - sizeof h - h.len);
      have -= sizeof h + h.len;
    }
  }
  return 1;
}
static void each(uint32_t type, const uint8_t *d, uint32_t n) {
  (void)n;
  switch (type) {
    case WSD_EV_HELLO: {
      const struct wsd_hello_reply *r = (const void *)d;
      if (!width) { width = r->display_width_px; height = r->display_height_px; stride = (width * 4 + 255) & ~255u; printf("size %u %u\n", width, height); }
      break;
    }
    case WSD_EV_FOCUS: printf("focus %u\n", ((const struct wsd_window_flag *)d)->value); break;
    case WSD_EV_APP_DEACTIVATED: printf("deactivated\n"); break;
    case WSD_EV_KEY: { const struct wsd_ev_key *k = (const void *)d; printf("key %u %u\n", k->mac_keycode, k->flags & WSD_KEY_DOWN); break; }
    case WSD_EV_BUTTON: { const struct wsd_ev_button *b = (const void *)d; printf("button %u %u\n", b->button, b->down); break; }
    case WSD_EV_RELEASE: { uint32_t id = ((const struct wsd_ev_release *)d)->buffer_id; if (id && id <= BUFFERS) busy[id - 1] = 0; break; }
    case WSD_EV_PRESENTED: if (((const struct wsd_ev_presented *)d)->presented_ns) shown++; else zero++; break;
    case WSD_EV_ERROR: printf("error %d of request %u\n", ((const struct wsd_ev_error *)d)->code, ((const struct wsd_ev_error *)d)->request_type); break;
    default: break;
  }
}

/* What Wine's driver asks for a full-screen game that locks its cursor in the middle, and for one that lets it go. */
static void clip(int locked) {
  struct wsd_cursor_clip c = {WIN, 1, locked ? (int32_t)width / 2 : 0, locked ? (int32_t)height / 2 : 0, locked ? 1 : width, locked ? 1 : height};
  say(WSD_CURSOR_CLIP, &c, sizeof c, -1);
}

static const char *folder;
static int command(char *line) {
  char name[16];
  int x, y, w, h;
  double fps;
  if (sscanf(line, "scene %lf %7s", &fps, name) == 2 && fps >= 1) {
    if (!walls[0]) {
      walls[0] = read_wall(folder, "wall");
      walls[1] = read_wall(folder, "blank");
      char path[1024];
      snprintf(path, sizeof path, "%s/poses.txt", folder);
      if (!(poses = fopen(path, "w"))) die(path);
    }
    strcpy(moves.next, name);
    every = (uint64_t)(1e9 / fps);
    now_shown = SCENE;
  } else if (sscanf(line, "text %15s", name) == 1) written = !strcmp(name, "on");
  else if (sscanf(line, "sky %15s", name) == 1) sky = !strcmp(name, "on");
  else if (sscanf(line, "show %15s", name) == 1) every = 16666667, now_shown = !strcmp(name, "wheel") ? 0 : !strcmp(name, "qm") ? 1 : !strcmp(name, "beside") ? 3 : !strcmp(name, "camera") ? 4 : !strcmp(name, "larger") ? 5 : 2;
  else if (!strncmp(line, "lock", 4)) clip(1);
  else if (!strncmp(line, "free", 4)) clip(0);
  else if (!strncmp(line, "stop", 4)) going = 0;
  else if (!strncmp(line, "go", 2)) going = 1;
  else if (!strncmp(line, "hide", 4)) flag(WSD_WINDOW_MINIMIZE, 1);
  else if (!strncmp(line, "unhide", 6)) flag(WSD_WINDOW_MINIMIZE, 0);
  else if (sscanf(line, "window %d %d %d %d", &x, &y, &w, &h) == 4) {
    flag(WSD_WINDOW_FULLSCREEN, 0);
    struct wsd_window_frame f = {WIN, WSD_FRAME_MOVE | WSD_FRAME_SIZE, x, y, (uint32_t)w, (uint32_t)h};
    say(WSD_WINDOW_SET_FRAME, &f, sizeof f, -1);
  } else if (!strncmp(line, "full", 4)) flag(WSD_WINDOW_FULLSCREEN, 1);
  else if (!strncmp(line, "quit", 4)) return 0;
  printf("did %s", line);
  return 1;
}

int main(int argc, char **argv) {
  if (argc < 3) return 2;
  setvbuf(stdout, NULL, _IOLBF, 0);
  struct sockaddr_un a = {.sun_family = AF_UNIX};
  strncpy(a.sun_path, argv[1], sizeof a.sun_path - 1);
  sock = socket(AF_UNIX, SOCK_STREAM, 0);
  if (connect(sock, (struct sockaddr *)&a, sizeof a)) die("connect");
  struct wsd_hello hello = {WSD_PROTOCOL_VERSION, (uint32_t)getpid()};
  say(WSD_HELLO, &hello, sizeof hello, -1);
  for (int i = 0; i < 100 && !width; i++) { hear(each); usleep(20000); }
  if (!width) die("no hello");
  folder = argv[2];
  /* the pictures are made once the size is known */
  char line[128];
  if (!fgets(line, sizeof line, stdin)) return 1;
  const char *names[6] = {"wheel", "qm", "none", "beside", "camera", "larger"};
  for (int i = 0; i < 6; i++) pictures[i] = read_picture(argv[2], names[i]);
  for (uint32_t i = 0; i < BUFFERS; i++) attach(i);
  struct { struct wsd_window_create c; char title[16]; } made = {{WIN, width, height, WSD_STYLE_BORDERLESS}, "overlay check"};
  say(WSD_WINDOW_CREATE, &made, sizeof made.c + 13, -1);
  flag(WSD_WINDOW_SHOW, 1);
  flag(WSD_WINDOW_FULLSCREEN, 1);
  struct wsd_window w = {WIN};
  say(WSD_WINDOW_FOCUS, &w, sizeof w, -1);
  flag(WSD_CURSOR_VISIBLE, 0);
  flag(WSD_RELATIVE_MOUSE, 1);
  fcntl(0, F_SETFL, O_NONBLOCK);
  uint64_t due = now_ns(), said = due;
  size_t got = 0;
  for (;;) {
    if (!hear(each)) { printf("gone\n"); return 0; }
    ssize_t n = read(0, line + got, sizeof line - 1 - got);
    if (n == 0) break;
    if (n > 0) {
      got += (size_t)n;
      char *end;
      while ((end = memchr(line, '\n', got))) {
        char one[128];
        size_t k = (size_t)(end - line) + 1;
        memcpy(one, line, k);
        one[k] = 0;
        memmove(line, line + k, got - k);
        got -= k;
        if (!command(one)) goto out;
      }
    }
    uint64_t t = now_ns();
    if (t >= due) {
      due = (t - due > 3 * every ? t : due) + every;
      for (int i = 0; going && i < BUFFERS; i++) {
        if (busy[i]) continue;
        if (now_shown == SCENE) draw_scene(pixels[i], serial + 1);
        else for (uint32_t y = 0; y < height; y++) memcpy(pixels[i] + (size_t)y * stride, pictures[now_shown] + (size_t)y * width * 4, width * 4);
        if (now_shown != SCENE) ((uint32_t *)pixels[i])[0] = 0xff000000u | (uint32_t)(serial * 40503u & 0xffffff); /* never twice the same frame */
        busy[i] = 1;
        struct wsd_present p = {WIN, (uint32_t)i + 1, ++serial, now_ns()};
        say(WSD_PRESENT, &p, sizeof p, -1);
        break;
      }
    }
    if (t - said > 500000000) { said = t; printf("shown %llu zero %llu\n", (unsigned long long)shown, (unsigned long long)zero); }
    usleep(1000);
  }
out:
  flag(WSD_RELATIVE_MOUSE, 0);
  flag(WSD_CURSOR_VISIBLE, 1);
  flag(WSD_WINDOW_FULLSCREEN, 0);
  usleep(100000);
  say(WSD_QUIT, NULL, 0, -1);
  usleep(200000);
  return 0;
}
