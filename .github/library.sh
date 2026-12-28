#!/bin/sh
# Says which copy of Docker's library a workflow takes its images from: Google's, or Amazon's when Google's does
# not answer for every image that is named. Amazon's public registry holds hosted runners back for minutes at a
# time (it answers 429, for one image while it answers for another, and after it answered a moment before), and a
# job that fetches an image by its name then fails on that and on nothing of its own. On 2026-12-28 it did so to
# nine runs, and Google's mirror to none.
#
#   sh .github/library.sh alpine:3.25 ubuntu:26.04
#
# Every tool in a job is given the same copy, so what is timed side by side came from one place. Which copy it
# was is said on standard error, and so is in the job's log beside the timings.
kinds="Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json"
amazon=public.ecr.aws

# Whether a copy answers for one image: its name, and the image as NAME:TAG.
answers() {
  name=${2%%:*}
  case $1 in
    google) code=$(curl -s -o /dev/null -I -m 20 -w '%{http_code}' -H "$kinds" \
      "https://mirror.gcr.io/v2/library/$name/manifests/${2##*:}") ;;
    amazon)
      pass=$(curl -s -m 20 "https://$amazon/token/?service=$amazon&scope=repository:docker/library/$name:pull" |
        sed -n 's/.*"token":"\([^"]*\)".*/\1/p')
      code=$(curl -s -o /dev/null -I -m 20 -w '%{http_code}' -H "$kinds" -H "Authorization: Bearer $pass" \
        "https://$amazon/v2/docker/library/$name/manifests/${2##*:}") ;;
  esac
  echo "$1's copy of Docker's library answered ${code:-nothing} for $2" >&2
  test "$code" = 200
}

library=mirror.gcr.io/library
for copy in google amazon; do
  all=yes
  for image in "$@"; do
    answers "$copy" "$image" || { all=no; break; }
  done
  if test "$all" = yes; then
    test "$copy" = amazon && library=$amazon/docker/library
    break
  fi
done
echo "images are taken from $library" >&2
echo "$library"
