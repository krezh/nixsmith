# The tests create a database each, and nothing in them has to survive a crash.
{
  fsync = "off";
  full_page_writes = "off";
  synchronous_commit = "off";
}
