/* For the test alone, put into the caged process: a socket for every address becomes one for 127.0.0.1, and no multicast group is joined. */
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <sys/socket.h>

#define INSTEAD(mine, theirs) \
	__attribute__((used, section("__DATA,__interpose"))) static struct { const void *a, *b; } instead_##theirs = {(const void *)&mine, (const void *)&theirs};

static int my_bind(int s, const struct sockaddr *a, socklen_t l)
{
	if (a && a->sa_family == AF_INET && ((const struct sockaddr_in *)a)->sin_addr.s_addr == INADDR_ANY) {
		struct sockaddr_in b = *(const struct sockaddr_in *)a;
		b.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
		return bind(s, (struct sockaddr *)&b, l);
	}
	if (a && a->sa_family == AF_INET6 && IN6_IS_ADDR_UNSPECIFIED(&((const struct sockaddr_in6 *)a)->sin6_addr)) {
		struct sockaddr_in6 b = *(const struct sockaddr_in6 *)a;
		inet_pton(AF_INET6, "::ffff:127.0.0.1", &b.sin6_addr);
		return bind(s, (struct sockaddr *)&b, l);
	}
	return bind(s, a, l);
}

static int my_setsockopt(int s, int level, int option, const void *v, socklen_t l)
{
	if ((level == IPPROTO_IP && (option == IP_ADD_MEMBERSHIP || option == MCAST_JOIN_GROUP)) || (level == IPPROTO_IPV6 && (option == IPV6_JOIN_GROUP || option == MCAST_JOIN_GROUP))) {
		errno = EPERM;
		return -1;
	}
	return setsockopt(s, level, option, v, l);
}

INSTEAD(my_bind, bind)
INSTEAD(my_setsockopt, setsockopt)
