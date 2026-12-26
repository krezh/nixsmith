/* Prints which of its arguments can be reached. Each is a name with either the address and port of
 * a server or an absolute path, such as `s3=10.0.0.1:3900` or `job=/run/nixsmith`. */
#include <arpa/inet.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int connects(char *address) {
  char *port = strchr(address, ':');
  struct sockaddr_in server = {.sin_family = AF_INET, .sin_port = htons(atoi(port + 1))};
  *port = 0;
  if (inet_pton(AF_INET, address, &server.sin_addr) != 1) exit(2);
  int connection = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK, 0);
  connect(connection, (struct sockaddr *)&server, sizeof server);
  struct pollfd wait = {.fd = connection, .events = POLLOUT};
  int error = 1;
  socklen_t size = sizeof error;
  if (poll(&wait, 1, 3000) == 1) getsockopt(connection, SOL_SOCKET, SO_ERROR, &error, &size);
  close(connection);
  return error == 0;
}

int main(int count, char **arguments) {
  for (int i = 1; i < count; i++) {
    char *target = strchr(arguments[i], '=');
    *target++ = 0;
    if (target[0] == '/' ? access(target, F_OK) == 0 : connects(target)) puts(arguments[i]);
  }
  puts("end");
  int output = open(getenv("out"), O_CREAT | O_WRONLY, 0644);
  return write(output, "end\n", 4) != 4;
}
