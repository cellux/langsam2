(let [[a b c] [1 2 3]
      [d & rest] [4 5 6]
      [e f &opt (g 7) (h 8 h?)] [9 10]
      [i [j k] & rest2] [11 (list 12 13) 14 15]]
  (list a b c d rest e f g h h? i j k rest2))
