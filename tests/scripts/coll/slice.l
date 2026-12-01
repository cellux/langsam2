(let [v @[10 20 30 40]
      s (slice v 1 3)]
  (put! s 0 99)
  v)
