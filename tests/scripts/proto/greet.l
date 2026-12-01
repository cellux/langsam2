(defprotocol Greet
  (greet [x]))

(extend-type Int
  Greet
  (greet [x] "int"))

(extend-type Vector
  Greet
  (greet [x] "vec"))

(str (greet 1) " " (greet @[1 2]))
