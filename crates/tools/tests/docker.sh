case "$1" in
  version) echo 'V "29.1.0"' ;;
  ps)
    case "$*" in
      *-aq*) printf 'a\nb\n' ;;
      *)
        echo 'C {"id":"0123456789ab","name":"web","image":"nginx:1","state":"running","status":"Up 2 hours (healthy)","ports":"80/tcp","networks":"site","project":"site"}'
        echo 'C {"id":"ba9876543210","name":"velho","image":"nginx:1","state":"exited","status":"Exited (0) 2 days ago","ports":"","networks":"bridge","project":""}'
        ;;
    esac ;;
  images)
    echo 'I {"id":"sha256:aa","repository":"nginx","tag":"1","size":"50MB","created":"2 weeks ago"}'
    echo 'I {"id":"sha256:bb","repository":"<none>","tag":"<none>","size":"50MB","created":"3 weeks ago"}'
    ;;
  inspect) printf 'U "sha256:aa"\nU "sha256:aa"\n' ;;
  system) echo 'D {"kind":"Images","size":"100MB","reclaimable":"50MB (50%)"}' ;;
  stats) echo '{"id":"0123456789ab","cpu":"12.50%","memory":"95MiB / 8GiB","share":"1.16%","network":"1kB / 2kB","disk":"0B / 0B"}' ;;
  logs) printf '\033[31mvermelho\033[0m\r\nfim\n' ;;
  image) printf 'deleted: sha256:bb\n\nTotal reclaimed space: 1.2GB\n' ;;
  rmi) echo 'image is being used' >&2; exit 1 ;;
  pull) sleep 1; echo 'Status: up to date' ;;
esac
