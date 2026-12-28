#!/bin/sh
# Says which copy of Docker's library a workflow takes its images from: Amazon's, or Google's when Amazon's does
# not answer. Amazon's public registry holds hosted runners back for minutes at a time (it answers 429), and a job
# that fetches an image by its name then fails on that and on nothing of its own.
#
# Every tool in a job is given the same copy, so what is timed side by side came from one place. Which copy it
# was is said on standard error, and so is in the job's log beside the timings.
kinds="Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json"
amazon=public.ecr.aws
pass=$(curl -s -m 20 "https://$amazon/token/?service=$amazon&scope=repository:docker/library/alpine:pull" |
  sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
code=$(curl -s -o /dev/null -I -m 20 -w '%{http_code}' -H "$kinds" -H "Authorization: Bearer $pass" \
  "https://$amazon/v2/docker/library/alpine/manifests/3.25")
if test "$code" = 200; then
  library=$amazon/docker/library
else
  library=mirror.gcr.io/library
fi
echo "Amazon's copy of Docker's library answered ${code:-nothing}: images are taken from $library" >&2
echo "$library"
