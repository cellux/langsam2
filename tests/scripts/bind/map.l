(let [{a :a b :b} {:a 1 :b 2 :c 3}
      {:keys [c d (e 9)]} {:c 3 :d 4}
      {:keys [(f 5)]} {:f nil}]
  (list a b c d e f))
