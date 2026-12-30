// The engine's own reader of the tracker block (host/trackers.mm), given the memory in a file: takes it as vrhost does, says what the game
// would be told, hands two words of a headset back, and leaves the memory in the file.
#include "host/trackers.h"
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <sys/mman.h>
#include <time.h>

int64_t now_ns() { return (int64_t)clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }

int main(int, char** a)
{
	const int fd = open(a[1], O_RDWR);
	char* memory = (char*)mmap(nullptr, 65536, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	auto trackers = Trackers::from(memory, std::string(a[2]) + "/");
	if (!trackers)
		return 1;
	trackers->turn(now_ns());
	const int file = open((std::string(a[2]) + "/" VRT_FILE).c_str(), O_RDONLY);
	auto* told = (const vrt_block*)mmap(nullptr, sizeof(vrt_block), PROT_READ, MAP_SHARED, file, 0);
	for (const vrt_tracker& t : told->tracker)
		if (t.serial[0])
			printf("%s|%s|%u|%u|%.2f|%lld|%.3f %.3f %.3f %.3f|%.3f %.3f %.3f|%.3f %.3f %.3f|%.3f %.3f %.3f\n", t.serial, t.name, t.part, t.flags, t.battery, (long long)t.at_ns, t.q[0], t.q[1], t.q[2], t.q[3],
			       t.p[0], t.p[1], t.p[2], t.linear[0], t.linear[1], t.linear[2], t.angular[0], t.angular[1], t.angular[2]);
	vrt_look l = {};
	l.headset_ns = 1000, l.valid = VRT_HEAD | VRT_RIGHT | VRT_RIGHT_LINEAR | VRT_RIGHT_ANGULAR;
	l.head = {{0, 0, 0, 1}, {0.1f, 1.6f, 0.2f}, 0}, l.grip[1] = {{0, 1, 0, 0}, {0.4f, 1.0f, -0.3f}, 0};
	l.linear[2][0] = 0.5f, l.angular[2][2] = 0.25f;
	trackers->heard(1, 0, l);
	l.headset_ns = 2000, l.head.p[0] = 0.2f;
	trackers->heard(2, 0, l);
}
